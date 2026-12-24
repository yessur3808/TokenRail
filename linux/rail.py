"""TokenRail desktop panel. All reads and mutations go through the Rust core."""
import json
import math

from pathlib import Path
import subprocess
import sys
import threading

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

ICONS = Path(__file__).parent / "icons"
CSS = b"""
#rail {background: #141519; color: #fafaff; font-size: 14px;}
#rail button {background: none; border: none; box-shadow: none; color: #fafaff;
              text-shadow: none; border-radius: 12px; padding: 5px 8px;}
#rail button:hover, #rail button:focus {background: #272831;}
#rail #value {font-weight: bold; font-size: 16px;}
#rail #sub {font-size: 12px; color: #bcbec9;}
#rail #dot {color: #70f6d1; padding: 0; min-width: 18px; min-height: 64px;}
#rail separator {background: #303138;}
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


def ring(row):
    key = row["id"].lower()
    brands = [("claude", "claude", "#ff9e80"), ("gemini", "gemini", "#87b8ff"),
              ("gpt", "openai", "#b69aff"), ("codex", "openai", "#b69aff"),
              ("grok", "grok", "#eeeeff"), ("ollama", "ollama", "#67e4c4"),
              ("deepseek", "deepseek", "#87b8ff"), ("cursor", "cursor", "#ccccff")]
    icon, color = next(((i, c) for k, i, c in brands if k in key), ("TokenRail", "#70f6d1"))
    badge = "antigravity-color" if key.startswith("antigravity · ") else (
        "cursor" if key.startswith("cursor · ") and icon != "cursor" else None)

    def load(name, size):
        return GdkPixbuf.Pixbuf.new_from_file_at_scale(str(ICONS / (name + ".svg")), size, size, True)

    glyph = load(icon, 23)
    corner = load(badge, 14) if badge else None

    def paint(_, cr):
        cr.set_line_width(3)
        cr.set_line_cap(1)
        for amount, tint in [(1, "#3c3d46"), (row["fraction"], color)]:
            if amount:
                cr.set_source_rgb(*(int(tint[i:i+2], 16) / 255 for i in (1, 3, 5)))
                cr.arc(23, 23, 19.5, -math.pi / 2, math.tau * amount - math.pi / 2)
                cr.stroke()
        Gdk.cairo_set_source_pixbuf(cr, glyph, 12, 12)
        cr.paint()
        if corner:
            cr.set_source_rgb(.16, .17, .2)
            cr.arc(9, 37, 9, 0, math.tau)
            cr.fill()
            Gdk.cairo_set_source_pixbuf(cr, corner, 2, 30)
            cr.paint()

    area = Gtk.DrawingArea()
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
        self.dialog = None
        self.folded = False
        self.timer = None
        self.docked = self.get_display().get_name().startswith(":")
        self.connect("size-allocate", self.place)
        self.connect("enter-notify-event", self.enter)
        self.connect("leave-notify-event", self.leave)
        self.panel = box(True, 1)
        self.add(self.panel)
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
        if self.folded:
            self.folded = False
            self.render()
            self.refresh()

    def leave(self, _, event):
        if event.detail != Gdk.NotifyType.INFERIOR:
            self.schedule()

    def schedule(self):
        if self.docked and not self.timer:
            self.timer = GLib.timeout_add_seconds(3, self.fold)

    def fold(self):
        self.timer = None
        if not self.dialog and self.data["rows"]:
            self.folded = True
            self.render()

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

    def install(self, data):
        if data != self.data:
            self.data = data
            self.render()

    def render(self):
        for widget in self.panel.get_children():
            widget.destroy()
        if self.folded:
            dot = button("●", self.enter)
            dot.set_name("dot")
            dot.get_accessible().set_name("Show TokenRail")
            self.panel.add(dot)
        else:
            self.draw_rows()
        self.show_all()
        self.resize(1, 1)

    def draw_rows(self):
        main = box(True, 3)
        main.set_border_width(6)
        self.panel.add(main)
        head = box()
        main.add(head)
        drag = Gtk.EventBox()
        prefs = self.data["settings"]
        drag.add(label("Usage" if prefs["minimal"] else "TokenRail"))
        if not self.docked:
            drag.connect("button-press-event", lambda _, e: self.begin_move_drag(
                e.button, int(e.x_root), int(e.y_root), e.time))
        head.pack_start(drag, True, True, 8)
        gear = button("⚙", self.settings)
        gear.set_tooltip_text("TokenRail settings")
        head.pack_end(gear, False, False, 0)
        main.add(Gtk.Separator())
        if not self.data["rows"]:
            main.add(button("Choose models" if self.data["models"] else "Add a model", self.settings))
        for row in self.data["rows"]:
            line = box()
            line.add(ring(row))
            if not prefs["minimal"]:
                names = box(True, 1)
                names.add(label(row["name"]))
                if row["source"]:
                    names.add(label(row["source"], "sub"))
                line.pack_start(names, True, True, 2)
            line.pack_end(label(row["value"], "value"), False, False, 3)
            details = (f'{row["id"]}\n{row["quota"]}   ·   {row["cost"]}\n'
                       f'{row["input"]:,} input   ·   {row["output"]:,} output\n'
                       f'{row["cached"]:,} cache read   ·   {row["write"]:,} write\n'
                       f'{row["total"]:,} total tokens')
            if row["reset"]:
                details += "\nResets " + row["reset"]
            item = Gtk.Button()
            item.add(line)
            item.set_tooltip_text(details)
            item.get_accessible().set_name(row["id"] + " " + row["value"])
            item.connect("clicked", lambda _, text=details: self.message(text))
            main.add(item)

    def message(self, text):
        dialog = Gtk.MessageDialog(transient_for=self.dialog or self, modal=True,
                                   buttons=Gtk.ButtonsType.CLOSE, text="TokenRail")
        dialog.format_secondary_text(text)
        dialog.run()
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
            ("display", "Display", {"Percent": "Percent", "Tokens": "Tokens", "Money": "Cost"}),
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
