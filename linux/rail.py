"""TokenRail desktop panel. All reads and mutations go through the Rust core."""
import json
import math
import os
import shutil

from pathlib import Path
import subprocess
import sys
import threading

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

ICONS = Path(__file__).parent / "icons"
TRACES = json.loads((ICONS / "traces.json").read_text())
CSS = b"""
#rail {background: transparent; color: #fafaff; font-size: 14px;}
#rail button {background: none; border: none; box-shadow: none; color: #fafaff;
              text-shadow: none; border-radius: 12px; padding: 5px 8px;}
#rail button:hover, #rail button:focus {background: #272831;}
#rail #value {font-family: "Ubuntu Sans", "Ubuntu", sans-serif; font-weight: 300; font-size: 20px;}
#rail #sub {font-size: 12px; color: #bcbec9;}
#rail #dot {background: transparent; padding: 0; min-width: 36px; min-height: 48px;}
#rail.light, #rail.light button, #rail.light label {color: #151922;}
#rail.light #sub {color: #414957;}
#rail.light button:hover, #rail.light button:focus {background: #e0e5ed;}
"""


def core(*args, change=None):
    proc = subprocess.run([sys.argv[1], "desktop-data", *args], text=True,
                          input=json.dumps(change), capture_output=True)
    if proc.returncode:
        raise ValueError(proc.stderr.strip())
    return json.loads(proc.stdout)


def label(text, style="", width=22):
    widget = Gtk.Label(label=text, xalign=0, name=style)
    widget.set_ellipsize(Pango.EllipsizeMode.END)
    widget.set_max_width_chars(width)
    return widget


def button(title, callback):
    widget = Gtk.Button(label=title)
    widget.connect("clicked", lambda _: callback())
    return widget


def box(vertical=False, spacing=6):
    return Gtk.Box(orientation=Gtk.Orientation.VERTICAL if vertical else Gtk.Orientation.HORIZONTAL,
                   spacing=spacing)


# The ring and the strands drawn during expansion use the same palette.
ORB_DARK = (0xff528e, 0xb58aff, 0x48f4ff)
ORB_LIGHT = (0xae106a, 0x5322ce, 0x0054b5)


def meter_color(t, light):
    pink, violet, blue = ORB_LIGHT if light else ORB_DARK
    start, end, mix = (pink, violet, t * 2) if t < .5 else (violet, blue, t * 2 - 1)
    return tuple(((start >> shift) & 255) * (1 - mix) + ((end >> shift) & 255) * mix
                 for shift in (16, 8, 0))


def ring(row):
    key = row["id"].lower()
    brands = ("claude", "gemini", "gpt", "codex", "grok", "ollama", "deepseek", "cursor")
    icon = next((brand for brand in brands if brand in key), "TokenRail")
    if icon in ("gpt", "codex"):
        icon = "openai"
    badge = "antigravity-color" if key.startswith("antigravity · ") else (
        "cursor" if key.startswith("cursor · ") and icon != "cursor" else None)

    def load(name, size):
        return GdkPixbuf.Pixbuf.new_from_file_at_scale(str(ICONS / (name + ".svg")), size, size, True)

    glyph = load(icon, 23)
    corner = load(badge, 14) if badge else None

    def paint(widget, cr):
        rail = widget.get_toplevel()
        light = rail.light
        # KWin blurs the desktop without applying a light/dark material.
        # Limit bleed through the dial while leaving the rail glass alone.
        exposure = 1 - rail.surface_opacity()
        backing = 1 - .29 / exposure if exposure > .29 else 0.
        if light or backing:
            if light:
                cr.set_source_rgba(1, 1, 1, .48 + .52 * backing)
            else:
                cr.set_source_rgba(*rail.surface_color(), backing)
            cr.arc(23, 23, 23, 0, math.tau)
            cr.fill()
        # Match the AppKit dial, including the partly filled leading dot.
        guide = (96, 115, 145) if light else (248, 248, 250)
        guide_alpha = .51 if light else .48
        count = 28 if row["has_meter"] else 0
        progress = row["fraction"] * count
        span = max(2., progress - 1)
        for i in range(count):
            angle = math.tau * i / count
            amount = min(1., max(0., progress - i))
            t = min(1., i / span)
            accent = meter_color(t, light) if amount else guide
            growth = .45 + .32 * t
            rgb = [(g + (a - g) * amount) / 255 for g, a in zip(guide, accent)]
            cr.set_source_rgba(*rgb, guide_alpha + (1 - guide_alpha) * amount)
            cr.arc(23 + 19.5 * math.sin(angle), 23 - 19.5 * math.cos(angle),
                   .80 + growth * amount, 0, math.tau)
            cr.fill()
        Gdk.cairo_set_source_pixbuf(cr, glyph, 12, 12)
        if light and icon != "TokenRail":
            template = cr.get_source()
            cr.set_source_rgb(.082, .098, .133)
            cr.mask(template)
        else:
            cr.paint()
        if corner:
            cr.set_source_rgb(.16, .17, .2)
            cr.arc(9, 37, 9, 0, math.tau)
            cr.fill()
            Gdk.cairo_set_source_pixbuf(cr, corner, 2, 30)
            cr.paint()

    area = Gtk.DrawingArea()
    area.trace_id = icon
    area.set_size_request(46, 46)
    area.connect("draw", paint)
    return area


class Rail(Gtk.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title="TokenRail", name="rail")
        self.set_icon_from_file(str(ICONS / "TokenRail.svg"))
        self.set_decorated(False)
        self.set_keep_above(True)
        self.set_resizable(False)
        self.data = None
        self.busy = False
        self.detail = None
        self.dialog = None
        self.folded = False
        self.atlases = {}
        settings = self.get_settings()
        motion = settings.connect("notify::gtk-enable-animations", self.motion_changed)
        self.connect("destroy", lambda *_: settings.disconnect(motion))
        self.timer = None
        self.docked = self.get_display().get_name().startswith(":")
        self.connect("size-allocate", self.place)
        self.connect("enter-notify-event", self.enter)
        self.connect("leave-notify-event", self.leave)
        screen = self.get_screen()
        visual = screen.get_rgba_visual()
        if visual:
            self.set_visual(visual)
        self.transparent = bool(visual and screen.is_composited())
        self.can_blur = (self.transparent and self.docked and
                         "KDE" in os.getenv("XDG_CURRENT_DESKTOP", "") and bool(shutil.which("xprop")))
        if self.can_blur:
            from gi.repository import GdkX11  # Registers get_xid on X11 windows.
        self.blur_active = False
        self.preview = None
        self.light = False
        self.desktop = None
        schemas = Gio.SettingsSchemaSource.get_default()
        interface = "org.gnome.desktop.interface"
        schema = schemas.lookup(interface, True) if schemas else None
        if schema and schema.has_key("color-scheme"):
            self.desktop = Gio.Settings.new(interface)
            handler = self.desktop.connect("changed::color-scheme", self.theme_changed)
            self.connect("destroy", lambda *_: self.desktop.disconnect(handler))
        for name in ("gtk-theme-name", "gtk-application-prefer-dark-theme"):
            ident = settings.connect("notify::" + name, self.theme_changed)
            self.connect("destroy", lambda *_, i=ident: settings.disconnect(i))
        self.progress = self.target = 1.
        self.velocity = 0.
        self.tick_id = None
        self.destinations = []
        self.set_app_paintable(True)
        self.connect("draw", self.backdrop)
        self.panel = box(True, 1)
        overlay = Gtk.Overlay()
        overlay.add(self.panel)
        self.trails = Gtk.DrawingArea()
        self.trails.connect("draw", self.unfold)
        overlay.add_overlay(self.trails)
        overlay.set_overlay_pass_through(self.trails, True)
        self.add(overlay)
        self.install(core())
        GLib.timeout_add_seconds(15, self.refresh)
        self.refresh()
        self.schedule()

    def place(self, _, size):
        if self.docked:
            display = self.get_display()
            area = (display.get_primary_monitor() or display.get_monitor(0)).get_workarea()
            self.move(area.x + area.width - size.width, area.y + (area.height - size.height) // 2)

    def enter(self, *_):
        if self.timer:
            GLib.source_remove(self.timer)
            self.timer = None
        if self.target == 0.:
            self.animate_to(1.)
            self.refresh()

    def animate_to(self, target):
        self.target = target
        if not self.get_settings().get_property("gtk-enable-animations"):
            self.finish_motion()
            return
        # Keep the full window available until the last frame. On re-entry
        # the same spring reverses in place with its existing velocity.
        if self.folded:
            self.folded = False
            self.panel.set_opacity(0.)
            self.render()
        if self.tick_id is None:
            self.last_frame = GLib.get_monotonic_time()
            self.tick_id = self.add_tick_callback(self.advance)

    def advance(self, _, clock):
        now = clock.get_frame_time()
        dt = min(1 / 24, max(0., (now - self.last_frame) / 1_000_000))
        self.last_frame = now
        # Damped harmonic motion with the macOS response and damping.
        omega = math.tau / (.72 if self.target else .66)
        decay = .94 * omega
        freq = math.sqrt(omega ** 2 - decay ** 2)
        scale = math.exp(-decay * dt)
        c, s = math.cos(freq * dt), math.sin(freq * dt) / freq
        x, v = self.progress - self.target, self.velocity
        self.progress = self.target + scale * (x * c + (v + decay * x) * s)
        self.velocity = scale * (v * c - (decay * v + omega ** 2 * x) * s)
        if abs(self.progress - self.target) < .0012 and abs(self.velocity) < .0072:
            self.tick_id = None
            self.finish_motion()
            return False
        self.panel.set_opacity(self.ease((self.progress - .84) / .13))
        self.queue_draw()
        return True

    def finish_motion(self):
        if self.tick_id is not None:
            self.remove_tick_callback(self.tick_id)
            self.tick_id = None
        self.progress = self.target
        self.velocity = 0.
        self.panel.set_opacity(1.)
        if self.folded or not self.target:
            self.folded = not self.target
            self.render()
        self.queue_draw()

    def leave(self, _, event):
        if event.detail != Gdk.NotifyType.INFERIOR:
            self.schedule()

    def schedule(self):
        if self.docked and not self.timer:
            self.timer = GLib.timeout_add_seconds(3, self.fold)

    def fold(self):
        self.timer = None
        if not self.dialog and self.data["rows"]:
            self.animate_to(0.)

    def refresh(self):
        if not self.busy and not self.dialog:
            self.busy = True
            threading.Thread(target=self.fetch, daemon=True).start()
        return True

    def fetch(self):
        try:
            result = core("refresh")
        except (ValueError, OSError) as error:
            result = str(error)
        GLib.idle_add(self.loaded, result)

    def loaded(self, data):
        self.busy = False
        if isinstance(data, str):
            self.set_tooltip_text(data)
        elif not self.dialog:
            self.set_tooltip_text(None)
            self.install(data)
            if self.detail:
                dialog, name = self.detail
                row = next((r for r in data["rows"] if r["id"] == name), None)
                if row:
                    dialog.format_secondary_text(self.details(row))

    def install(self, data):
        if data != self.data:
            self.data = data
            self.render()

    def motion_changed(self, *_):
        self.finish_motion()

    @staticmethod
    def ease(t):
        t = max(0., min(1., t))
        return t * t * (3. - 2. * t)

    def theme_changed(self, *_):
        if self.data:
            self.update_glass()

    def system_light(self):
        scheme = self.desktop.get_string("color-scheme") if self.desktop else "default"
        if scheme in ("prefer-light", "prefer-dark"):
            return scheme == "prefer-light"
        settings = self.get_settings()
        return not (settings.get_property("gtk-application-prefer-dark-theme") or
                    "dark" in settings.get_property("gtk-theme-name").lower())

    def update_glass(self):
        style = self.preview or self.data["settings"]["appearance"]
        self.light = self.system_light() if style["tint"] == "System" else style["tint"] == "Light"
        context = self.get_style_context()
        if self.light:
            context.add_class("light")
        else:
            context.remove_class("light")
        active = bool(self.can_blur and style["glass"] and style["blur"] and style["transparency"])
        if active != self.blur_active:
            # KWin owns the blur radius. Other compositors get a tinted fallback.
            key = "_KDE_NET_WM_BLUR_BEHIND_REGION"
            args = ["-f", key, "32c", "-set", key, "0"] if active else ["-remove", key]
            subprocess.run(["xprop", "-id", hex(self.get_window().get_xid()), *args], check=False)
            self.blur_active = active
        self.queue_draw()

    def surface_color(self):
        return (.898, .914, .941) if self.light else (.078, .082, .098)

    def surface_opacity(self):
        style = self.preview or self.data["settings"]["appearance"]
        if self.transparent and style["glass"]:
            # Preserve legibility over text if native backdrop blur is absent.
            return 1. - style["transparency"] / (100 if self.blur_active else 165)
        return 1.

    def backdrop(self, widget, cr):
        width, height = widget.get_allocated_width(), widget.get_allocated_height()
        t = 1. if self.folded else max(0., min(1., self.progress))
        x, y = (width - 36) * (1 - t), (height - 48) * (1 - t) / 2
        radius = 16 if self.transparent else 0
        cr.save()
        cr.move_to(width, y)
        cr.arc_negative(x + radius, y + radius, radius, -math.pi / 2, -math.pi)
        cr.arc_negative(x + radius, height - y - radius, radius, math.pi, math.pi / 2)
        cr.line_to(width, height - y)
        cr.close_path()
        cr.set_source_rgba(*self.surface_color(), self.surface_opacity())
        cr.fill_preserve()
        edge = 0 if self.light else 1
        cr.set_source_rgba(edge, edge, edge, .18)
        cr.set_line_width(1)
        cr.stroke()
        cr.restore()

    def draw_orb(self, cr, x, y, size, opacity, animate=True):
        if self.light not in self.atlases:
            name = "orb-light.png" if self.light else "orb.png"
            self.atlases[self.light] = GdkPixbuf.Pixbuf.new_from_file(str(ICONS / name))
        frame = (GLib.get_monotonic_time() * 30 // 1_000_000) % 120 if animate else 0
        cr.save()
        cr.translate(x - size / 2, y - size / 2)
        atlas = self.atlases[self.light]
        tile = atlas.get_width() // 12
        cr.scale(size / tile, size / tile)
        cr.rectangle(0, 0, tile, tile)
        cr.clip()
        Gdk.cairo_set_source_pixbuf(cr, atlas, -tile * (frame % 12), -tile * (frame // 12))
        cr.paint_with_alpha(opacity)
        cr.restore()

    def draw_trace(self, cr, name, phase):
        # Same contour sweep and colors as the AppKit renderer. The overlay
        # only draws during motion, leaving the original SVG at rest.
        opacity = self.ease(phase / .21) * self.ease((1 - phase) / .23)
        if opacity <= .004:
            return
        strokes = TRACES.get(name, TRACES["fallback"])
        scale = (23 if name in TRACES else 39) / 240
        detail = self.ease((phase - .24) / .58)
        hues = ORB_LIGHT if self.light else ORB_DARK
        ink = (21, 25, 34) if self.light else (248, 248, 250)
        mix = self.ease((phase - .58) / .4)
        cr.set_line_join(1)
        cr.set_line_cap(1)
        for i, hue in enumerate(hues):
            for k in range(i, len(strokes), 3):
                points = strokes[k]
                last = len(points) - 1
                end = last if k < 3 else detail * last
                if not end:
                    continue
                for j in range(math.ceil(end) + 1):
                    x, y = points[j]
                    if j > end:
                        ax, ay = points[j - 1]
                        x += (ax - x) * (j - end)
                        y += (ay - y) * (j - end)
                    x, y = x * scale, y * scale
                    if k < 3:
                        u = j / last
                        lock = self.ease((phase - .52 * u) / .30)
                        angle = math.tau * (u + i / 3) + phase * 1.6
                        h = 11.8 * math.cos(angle)
                        v = (i - 1) * 5.4 - 6.2 * math.sin(angle)
                        x = (.6 * h + .8 * v) * (1 - lock) + x * lock
                        y = (.6 * v - .8 * h) * (1 - lock) + y * lock
                    if j:
                        cr.line_to(x, y)
                    else:
                        cr.move_to(x, y)
            rgb = [(((hue >> shift) & 255) * (1 - mix) + channel * mix) / 255
                   for shift, channel in zip((16, 8, 0), ink)]
            cr.set_line_width(2.8)
            cr.set_source_rgba(*rgb, .16 * opacity)
            cr.stroke_preserve()
            cr.set_line_width(1.05)
            cr.set_source_rgba(*rgb, .96 * opacity)
            cr.stroke()

    def unfold(self, widget, cr):
        if self.progress >= 1 or not self.destinations:
            return
        x, y = widget.get_allocated_width() - 18, widget.get_allocated_height() / 2
        middle = len(self.destinations) // 2
        for i, icon in enumerate(self.destinations):
            target = icon.translate_coordinates(self.panel, 23, 23)
            if not target:
                continue
            lag = .028 * abs(i + .5 - len(self.destinations) / 2)
            travel = max(0., (self.progress - lag) / (1 - lag))
            phase = 1.21 - 1.38 * math.sqrt(1 - travel)
            alpha = self.ease((.30 - phase) / .28)
            if i != middle:
                alpha *= self.ease((travel - .16) / .24)
            # GTK lays out the final icons at fixed coordinates. Arrive
            # there before the panel becomes opaque to avoid a double image.
            travel += (1 - travel) * self.ease((travel - .58) / .29)
            cr.save()
            cr.translate(x + (target[0] - x) * travel, y + (target[1] - y) * travel)
            if alpha > .004:
                self.draw_orb(cr, 0, 0, 28 + 10 * self.ease(travel / .47), alpha)
            self.draw_trace(cr, icon.trace_id, phase)
            cr.restore()

    def orb(self):
        area = Gtk.DrawingArea()
        area.set_size_request(28, 28)
        area.set_valign(Gtk.Align.CENTER)
        animate = self.get_settings().get_property("gtk-enable-animations")

        def paint(widget, cr):
            self.draw_orb(cr, widget.get_allocated_width() / 2, 14, 28, 1., animate)

        area.connect("draw", paint)
        if animate:
            def advance():
                area.queue_draw()
                return True
            timer = GLib.timeout_add(33, advance)
            area.connect("destroy", lambda *_: GLib.source_remove(timer))
        return area

    def render(self):
        self.destinations.clear()
        for widget in self.panel.get_children():
            widget.destroy()
        if self.folded:
            dot = Gtk.Button(name="dot")
            dot.add(self.orb())
            dot.connect("clicked", self.enter)
            dot.get_accessible().set_name("Show TokenRail")
            self.panel.add(dot)
        else:
            self.draw_rows()
        self.show_all()
        self.update_glass()
        self.resize(1, 1)

    def draw_rows(self):
        main = box(True, 3)
        main.set_border_width(6)
        self.panel.add(main)
        head = box()
        main.add(head)
        drag = Gtk.EventBox()
        prefs = self.data["settings"]
        if not prefs["minimal"]:
            drag.add(label("TokenRail"))
        else:
            drag.set_size_request(12, 24)
        if not self.docked:
            drag.set_tooltip_text("Drag to move")
            drag.connect("button-press-event", lambda _, e: self.begin_move_drag(
                e.button, int(e.x_root), int(e.y_root), e.time))
        refresh = Gtk.Button.new_from_icon_name("view-refresh-symbolic", Gtk.IconSize.BUTTON)
        refresh.set_tooltip_text("Refresh now")
        refresh.get_accessible().set_name("Refresh now")
        refresh.connect("clicked", lambda _: self.refresh())
        if prefs["minimal"]:
            head.pack_start(refresh, False, False, 0)
        head.pack_start(drag, True, True, 0 if prefs["minimal"] else 8)
        if not prefs["minimal"]:
            head.pack_start(refresh, False, False, 0)
        gear = button("⚙", self.settings)
        gear.set_tooltip_text("TokenRail settings")
        head.pack_end(gear, False, False, 0)
        head.set_margin_bottom(4)
        if not self.data["rows"]:
            main.add(button("Choose models" if self.data["models"] else "Add a model", self.settings))
        for row in self.data["rows"]:
            line = box()
            icon = ring(row)
            self.destinations.append(icon)
            line.add(icon)
            if not prefs["minimal"]:
                names = box(True, 1)
                names.add(label(row["name"]))
                if row["source"]:
                    names.add(label(row["source"], "sub"))
                line.pack_start(names, True, True, 2)
            value = row["value"]
            counter = label(value, "value")
            if value.endswith("%"):
                digits = GLib.markup_escape_text(value[:-1])
                counter.set_markup(f'{digits}<span size="65%">%</span>')
            reading = box(True, 0)
            counter.set_xalign(.5)
            reading.add(counter)
            if prefs["display"] == "Percent":
                caption = label(row["caption"], "sub")
                caption.set_xalign(.5)
                reading.add(caption)
            line.pack_end(reading, False, False, 3)
            item = Gtk.Button()
            item.add(line)
            item.set_tooltip_text(self.details(row))
            item.get_accessible().set_name(row["id"] + " " + row["value"] + " " + row["caption"])
            item.connect("clicked", lambda _, selected=row: self.show_details(selected))
            main.add(item)

    @staticmethod
    def details(row):
        quota = row["quota"]
        if row["managed"] and row["has_meter"]:
            quota = "Shared quota used · " + quota
        elif row["managed"] and not quota.startswith("Cached"):
            quota = "No live quota · Local tokens"
        elif not row["managed"] and row["has_meter"]:
            quota = "Local limit · " + quota
        new = f'{row["tokens"]:,} new tokens\n' if row["managed"] else ""
        details = (f'{row["id"]}\n{quota}   ·   {row["cost"]}\n'
                   f'{new}{row["input"]:,} input   ·   {row["output"]:,} output\n'
                   f'{row["cached"]:,} cache read   ·   {row["write"]:,} write\n'
                   f'{row["total"]:,} total tokens')
        if row["reset"]:
            details += "\nResets " + row["reset"]
        return details

    def show_details(self, row):
        self.refresh()
        self.message(self.details(row), row["id"])

    def message(self, text, row_id=None):
        dialog = Gtk.MessageDialog(transient_for=self.dialog or self, modal=True,
                                   buttons=Gtk.ButtonsType.CLOSE, text="TokenRail")
        dialog.format_secondary_text(text)
        if row_id is not None:
            self.detail = dialog, row_id
        dialog.run()
        self.detail = None
        dialog.destroy()

    def change(self, key, value):
        try:
            self.install(core("apply", change={key: value}))
            return True
        except ValueError as exc:
            self.message(str(exc))
            return False

    def edit(self, model=None):
        dialog = Gtk.Dialog(title=model["name"] if model else "Add model", transient_for=self.dialog, modal=True)
        dialog.add_buttons("Cancel", Gtk.ResponseType.CANCEL, "Save", Gtk.ResponseType.OK)
        grid = Gtk.Grid(column_spacing=16, row_spacing=6, margin=16)
        dialog.get_content_area().add(grid)
        entries = []
        for i, (title, value) in enumerate(model["fields"] if model else self.data["new"]):
            entry = Gtk.Entry(text=value)
            grid.attach(label(title), 0, i, 1, 1)
            grid.attach(entry, 1, i, 1, 1)
            entries.append(entry)
        dialog.show_all()
        while dialog.run() == Gtk.ResponseType.OK:
            if self.change("edit", {"name": model and model["name"],
                                    "fields": [e.get_text() for e in entries]}):
                self.list_models()
                break
        dialog.destroy()

    def list_models(self):
        for child in self.models.get_children():
            child.destroy()
        for model in self.data["models"]:
            line = box()
            check = Gtk.CheckButton(active=model["show"])
            check.set_tooltip_text("Show on rail")
            check.connect("toggled", self.visibility, model["name"])
            line.add(check)
            edit = Gtk.Button()
            edit.add(label(model["name"], width=36))
            edit.connect("clicked", lambda _, m=model: self.edit(m))
            line.pack_start(edit, True, True, 0)
            self.models.add(line)
        self.models.show_all()

    def visibility(self, check, name):
        if not self.change("visibility", {"name": name, "show": check.get_active()}):
            self.list_models()

    def settings(self):
        self.dialog = Gtk.Dialog(title="TokenRail settings", transient_for=self, modal=True)
        self.dialog.add_buttons("Quit TokenRail", Gtk.ResponseType.REJECT, "Done", Gtk.ResponseType.CLOSE)
        pane = box(True, 9)
        pane.set_border_width(16)
        self.dialog.get_content_area().add(pane)
        prefs = self.data["settings"]

        def select(combo, key):
            if self.change(key, combo.get_active_id()) and key == "source":
                self.list_models()

        for key, title, choices in [
            ("source", "Usage source", {"Live": "Live feed", "Manual": "Manual"}),
            ("display", "Display", {"Percent": "% or tokens", "Tokens": "Tokens", "Money": "Cost"}),
            ("period", "Period", {"Today": "Today", "Week": "Last 7 days", "Month": "Last 30 days"}),
            ("currency", "Currency", {c:c for c in self.data["currencies"]}),
        ]:
            line = box()
            line.pack_start(label(title), True, True, 0)
            combo = Gtk.ComboBoxText()
            for value, caption in choices.items():
                combo.append(value, caption)
            combo.set_active_id(self.data["currency"] if key == "currency" else prefs[key])
            combo.connect("changed", select, key)
            line.add(combo)
            pane.add(line)
        for key, title in [("minimal", "Minimal view"), ("capture", "Auto-capture local logs")]:
            check = Gtk.CheckButton(label=title, active=prefs["auto_capture" if key == "capture" else key])
            check.connect("toggled", lambda w, k=key: self.change(k, w.get_active()))
            pane.add(check)
        appearance = Gtk.Expander(label="Style")
        options = box(True, 6)
        appearance.add(options)
        pane.add(appearance)
        self.preview = dict(prefs["appearance"])
        glass = Gtk.CheckButton(label="Glass background", active=self.preview["glass"])
        options.add(glass)
        tint_row = box()
        tint_row.pack_start(label("Tint"), True, True, 0)
        tint = Gtk.ComboBoxText()
        for mode in ("System", "Light", "Dark"):
            tint.append(mode, mode)
        tint.set_active_id(self.preview["tint"])
        tint_row.add(tint)
        options.add(tint_row)
        line = box()
        line.add(label("Transparency"))
        opacity = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 80, 1)
        opacity.set_value(self.preview["transparency"])
        opacity.connect("format-value", lambda _, v: f"{v:.0f}%")
        line.pack_end(opacity, True, True, 0)
        options.add(line)
        blur = Gtk.CheckButton(label="Glass blur", active=bool(self.preview["blur"]))
        if self.can_blur:
            options.add(blur)
        else:
            options.add(label("Desktop blur unavailable" if self.transparent else
                              "Desktop transparency unavailable", width=48))

        def preview(*_):
            enabled = glass.get_active()
            line.set_sensitive(enabled and self.transparent)
            blur.set_sensitive(enabled)
            self.preview.update(glass=enabled, tint=tint.get_active_id(), transparency=int(opacity.get_value()))
            if self.can_blur:
                self.preview["blur"] = (prefs["appearance"]["blur"] or 80) if blur.get_active() else 0
            self.update_glass()

        tint.connect("changed", preview)
        glass.connect("toggled", preview)
        opacity.connect("value-changed", preview)
        blur.connect("toggled", preview)
        preview()
        pane.add(label("Show on rail  ·  Click a model to edit limits and prices", width=56))
        scroll = Gtk.ScrolledWindow(min_content_height=160, min_content_width=346)
        scroll.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.models = box(True)
        scroll.add(self.models)
        pane.add(scroll)
        self.list_models()
        pane.add(button("Add model", self.edit))
        self.dialog.show_all()
        result = self.dialog.run()
        style, self.preview = self.preview, None
        if style != self.data["settings"]["appearance"]:
            self.change("appearance", style)
            self.update_glass()
        self.dialog.destroy()
        self.dialog = None
        if result == Gtk.ResponseType.REJECT:
            self.destroy()
        else:
            self.refresh()
            self.schedule()


def activate(app):
    if app.get_windows():
        app.get_windows()[0].present()
        return
    styles = Gtk.CssProvider()
    styles.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), styles,
                                             Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    try:
        Rail(app)
    except ValueError as error:
        popup = Gtk.MessageDialog(text=str(error), buttons=Gtk.ButtonsType.CLOSE)
        popup.run()
        popup.destroy()


if __name__ == "__main__":
    application = Gtk.Application(application_id="org.curie.TokenRail",
                                  flags=Gio.ApplicationFlags.FLAGS_NONE)
    application.connect("activate", activate)
    sys.exit(application.run(sys.argv[:1]))
