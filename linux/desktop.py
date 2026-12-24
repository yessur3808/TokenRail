"""GTK desktop integration. One poller, notification stream and X11 grab per application."""
import os
import threading
import zlib

from gi.repository import GLib, Gio


def anchor(area, width, height, edge, position):
    dx, dy = max(0, area.width - width), max(0, area.height - height)
    t = min(100, position) / 100
    if edge == "Top":
        return area.x + round(dx * t), area.y
    return area.x + (dx if edge == "Right" else 0), area.y + round(dy * t)


def snap(area, width, height, x, y):
    x, y = x - area.x, y - area.y
    distance = {"Left": x, "Right": area.width - x, "Top": y}
    edge = min(distance, key=distance.get)
    point, length, size = (x, area.width, width) if edge == "Top" else (y, area.height, height)
    position = round(100 * (point - size / 2) / max(1, length - size))
    return {"edge": edge, "position": min(100, max(0, position))}


def screens(display):
    # GDK provides no portable display serial. Distinguish identical models by occurrence.
    seen = {}
    result = {}
    for i in range(display.get_n_monitors()):
        screen = display.get_monitor(i)
        model = screen.get_model() or "Display"
        name = (screen.get_manufacturer() or "") + "/" + model
        seen[name] = seen.get(name, 0) + 1
        key = zlib.crc32(f"{name}/{seen[name]}".encode())
        result[key] = (screen, f"{i + 1} · {model}")
    return result


def targets(display, prefs):
    mode = prefs["monitors"]
    if mode == "All":
        return [display.get_monitor(i) for i in range(display.get_n_monitors())]
    if mode == "Preferred":
        selected = screens(display).get(prefs["monitor_id"])
        if selected:
            return [selected[0]]
    if mode == "Follow":
        pointer = display.get_default_seat().get_pointer()
        if pointer:
            _, x, y = pointer.get_position()
            return [display.get_monitor_at_point(x, y)]
    return [display.get_primary_monitor() or display.get_monitor(0)]


class X11:
    def __init__(self):
        from Xlib import X, display
        self.display = display.Display()
        self.root = self.display.screen().root
        self.active, self.state, self.full = [self.display.intern_atom(key) for key in
            ("_NET_ACTIVE_WINDOW", "_NET_WM_STATE", "_NET_WM_STATE_FULLSCREEN")]
        self.key = self.display.keysym_to_keycode(ord("t"))
        base = X.ControlMask | X.Mod1Mask | X.ShiftMask
        self.masks = [base | extra for extra in (0, X.LockMask, X.Mod2Mask, X.LockMask | X.Mod2Mask)]
        self.grabbed = False

    def shortcut(self, enabled):
        from Xlib import X, error
        if self.grabbed == enabled or not self.key:
            return
        failure = error.CatchError(error.BadAccess)
        for mask in self.masks:
            if enabled:
                self.root.grab_key(self.key, mask, False, X.GrabModeAsync, X.GrabModeAsync,
                                   onerror=failure)
            else:
                self.root.ungrab_key(self.key, mask)
        self.display.sync()
        self.grabbed = enabled
        if failure.get_error():
            self.shortcut(False)

    def pressed(self):
        from Xlib import X
        pressed = False
        while self.display.pending_events():
            event = self.display.next_event()
            if event.type == X.KeyPress and event.detail == self.key:
                pressed = True
        return pressed and self.grabbed

    def fullscreen(self):
        from Xlib import Xatom, error
        active = self.root.get_full_property(self.active, Xatom.WINDOW)
        if active and len(active.value) and active.value[0]:
            window = self.display.create_resource_object("window", active.value[0])
            try:
                state = window.get_full_property(self.state, Xatom.ATOM)
                return bool(state and self.full in state.value)
            except error.BadWindow:  # Closed between the two property reads.
                pass
        return False


class Desktop:
    def __init__(self, panel, core):
        self.panels = [panel]
        self.display = panel.get_display()
        self.core = core
        self.busy = False
        self.version = 0
        self.alerts = set()
        self.x11 = None
        self.hidden = False
        self.poll = self.timer = None
        self.docked = (self.display.__class__.__name__ == "X11Display" and
                       os.getenv("XDG_SESSION_TYPE") != "wayland")

    def start(self):
        self.install(self.core())
        self.timer = GLib.timeout_add_seconds(15, self.refresh)
        self.refresh()

    def remove(self, panel):
        if panel.timer:
            GLib.source_remove(panel.timer)
        self.panels.remove(panel)
        if not self.panels:
            if self.timer:
                GLib.source_remove(self.timer)
            if self.poll:
                GLib.source_remove(self.poll)
            if self.x11:
                self.x11.display.close()

    def editing(self):
        return any(p.dialog or p.detail for p in self.panels)

    def refresh(self):
        if not self.busy and not any(p.dialog for p in self.panels):
            self.busy = True
            threading.Thread(target=self.fetch, args=(self.version,), daemon=True).start()
        return True

    def fetch(self, version):
        try:
            result = self.core("refresh")
        except (ValueError, OSError) as error:
            result = str(error)
        GLib.idle_add(self.loaded, version, result)

    def loaded(self, version, result):
        self.busy = False
        if not self.panels:
            return
        # The Rust history has already consumed any crossings. Keep those even
        # if an intervening edit makes the rest of this snapshot obsolete.
        if isinstance(result, dict):
            self.deliver(result)
        if version != self.version:
            return
        for panel in self.panels:
            panel.set_tooltip_text(result if isinstance(result, str) else None)
        if isinstance(result, dict) and not any(p.dialog for p in self.panels):
            self.install(result, delivered=True)

    def install(self, data, delivered=False):
        self.version += 1
        self.data = data
        prefs = data["settings"]
        if self.docked:
            if (prefs["shortcut"] or prefs["focus_mode"]) and not self.x11:
                self.x11 = X11()
            if self.x11:
                self.x11.shortcut(prefs["shortcut"])
            if self.poll:
                GLib.source_remove(self.poll)
                self.poll = None
            if prefs["shortcut"] or prefs["focus_mode"] or prefs["monitors"] == "Follow":
                self.poll = GLib.timeout_add(180 if prefs["shortcut"] else 500, self.sync)
        self.sync()
        if not delivered:
            self.deliver(data)

    def deliver(self, data):
        alerts = data["alerts"] if self.data["settings"]["notifications"] else []
        for message in dict.fromkeys(alerts):
            if message not in self.alerts:
                self.notify(message)
        self.alerts = set(alerts)

    def notify(self, message):
        bus = self.panels[0].get_application().get_dbus_connection()
        if bus:
            args = GLib.Variant("(susssasa{sv}i)", ("TokenRail", 0, "tokenrail", "TokenRail",
                                                    GLib.markup_escape_text(message), [], {}, -1))
            bus.call("org.freedesktop.Notifications", "/org/freedesktop/Notifications",
                     "org.freedesktop.Notifications", "Notify", args, None,
                     Gio.DBusCallFlags.NONE, 3000, None, None)

    def sync(self):
        prefs = self.data["settings"]
        first = self.panels[0]
        monitors = targets(self.display, prefs) if self.docked else [None]
        if not monitors:
            return True
        # Keep a dialog's parent alive when switching away from All displays.
        if len(monitors) < len(self.panels):
            self.panels.sort(key=lambda p: not (p.dialog or p.detail))
            for panel in self.panels[len(monitors):]:
                panel.destroy()
        while len(self.panels) < len(monitors):
            self.panels.append(type(first)(first.get_application(), self))
        pressed = self.x11 and self.x11.pressed()
        was_hidden = self.hidden
        self.hidden = bool(self.x11 and prefs["focus_mode"] and not self.editing() and self.x11.fullscreen())
        for panel, monitor in zip(self.panels, monitors):
            if not self.editing() or not panel.monitor or prefs["monitors"] != "Follow":
                panel.monitor = monitor
            if panel.data is not self.data:
                panel.install(self.data)
            if self.hidden:
                panel.hide()
            elif was_hidden:
                panel.show()
            if not self.hidden:
                panel.place()
                if pressed and not self.editing():
                    if panel.target:
                        panel.animate_to(0.)
                    else:
                        panel.enter()
                        panel.schedule()
        return True
