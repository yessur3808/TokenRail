"""Run from smoke.sh inside its isolated X server and bus with the .deb installed."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
from unittest.mock import Mock, patch

from Xlib import Xatom

sys.path.insert(0, "/usr/share/tokenrail")
from rail import Gtk, GLib, Rail, core
from gi.repository import GdkX11  # Registers get_xid
from desktop import anchor, screens, snap, targets, X11


def apply(key, value):
    return core("apply", change={key: value})


def run(home):
    os.environ["TOKENRAIL_HOME"] = home
    area = SimpleNamespace(x=-1000, y=20, width=1000, height=800)
    assert anchor(area, 100, 200, "Top", 50) == (-550, 20)
    assert anchor(area, 100, 200, "Right", 100) == (-100, 620)
    assert snap(area, 100, 200, -995, 420) == {"edge": "Left", "position": 50}
    assert snap(area, 100, 200, -500, 25) == {"edge": "Top", "position": 50}
    assert apply("dock", {"edge": "Top", "position": 125})["settings"]["position"] == 100
    assert apply("compact", True)["settings"]["minimal"]
    assert not apply("minimal", False)["settings"]["compact"]
    apply("compact", True)
    apply("capture", False)
    apply("notifications", True)
    apply("sort", "Urgent")
    usage = Path(home) / "usage.json"
    db = json.loads(usage.read_text())
    names = ["Codex · gpt-x", "Codex · gpt-y"]
    db["live"] = [dict(name=name, daily=0, token_cap=0, rates=[0]*4, days={}) for name in names]
    usage.write_text(json.dumps(db))
    now = int(time.time())
    for ago, used in [(400, .4), (200, .6), (0, .82)]:
        quota = dict(used=used, window="Session", reset=now+3600, valid_until=now+300, fetched_at=now-ago)
        (Path(home) / "account-usage.json").write_text(json.dumps(dict.fromkeys(names, quota)))
        data = core()
    assert len(data["days"]) == 30 and data["days"][0]["cost"]
    assert len(data["rows"]) == 1 and len(data["alerts"]) == 1
    row = data["rows"][0]
    assert row["group"] == "Codex · 2 models" and all(row["insight"].values())
    assert all(text in Rail.details(row) for text in row["insight"].values())
    assert not core()["alerts"]
    assert len(apply("group_quotas", False)["rows"]) == 2
    apply("group_quotas", True)

    app = Gtk.Application()
    app.register(None)
    panel = Rail(app)
    controller = panel.controller
    assert panel.accent and panel.speed > 1
    assert panel.destinations[0].get_parent().get_children() == [panel.destinations[0]]
    # Exercise the real event target, including the animation overlay.
    def pump():
        while Gtk.events_pending():
            Gtk.main_iteration_do(False)

    pump()
    head = panel.panel.get_children()[0].get_children()[0]
    grip = next(c for c in head if isinstance(c, Gtk.EventBox))
    x, y = grip.translate_coordinates(panel, grip.get_allocated_width() // 2, grip.get_allocated_height() // 2)
    subprocess.run(["xdotool", "mousemove", "--window", str(panel.get_window().get_xid()),
                    str(x), str(y), "mousedown", "1", "mousemove", "5", "420", "mouseup", "1"], check=True)
    panel.get_display().sync()
    pump()
    assert panel.data["settings"]["edge"] == "Left"
    monitor_id = next(iter(screens(panel.get_display())))
    panel.change("monitor_id", monitor_id)
    panel.change("monitors", "Preferred")
    assert targets(panel.get_display(), panel.data["settings"]) == [panel.monitor]
    assert targets(panel.get_display(), {"monitors": "Follow"}) == [panel.monitor]
    bus = Mock()
    with patch("desktop.targets", return_value=[panel.monitor, panel.monitor]), \
            patch.object(app, "get_dbus_connection", return_value=bus):
        controller.install(data)
        controller.install(data)
        assert len(controller.panels) == 2
        bus.call.assert_called_once()
        assert bus.call.call_args.args[4].unpack()[4] == data["alerts"][0]
    controller.sync()
    assert controller.panels == [panel]
    panel.change("smart_orb", False)
    assert panel.speed == 1 and panel.accent is None
    panel.change("focus_mode", True)
    # Exercise EWMH reads on a private test window without touching the X root.
    x11 = controller.x11
    dummy = x11.root.create_window(0, 0, 1, 1, 0, 0)
    dummy.change_property(x11.active, Xatom.WINDOW, 32, [dummy.id])
    dummy.change_property(x11.state, Xatom.ATOM, 32, [x11.full])
    with patch.object(x11, "root", dummy):
        controller.sync()
        assert not panel.get_visible()
    dummy.destroy()
    controller.sync()
    assert panel.get_visible()
    panel.change("shortcut", True)
    assert controller.x11.grabbed
    conflict = X11()
    conflict.shortcut(True)
    assert not conflict.grabbed
    conflict.display.close()
    subprocess.run(["xdotool", "key", "ctrl+alt+shift+t"], check=True)
    controller.sync()
    assert panel.target == 0
    panel.change("shortcut", False)
    assert not controller.x11.grabbed
    panel.enter()

    visited = []
    def visit_tabs():
        try:
            tabs = panel.dialog.get_content_area().get_children()[0]
            for i in range(tabs.get_n_pages()):
                tabs.set_current_page(i)
                assert tabs.get_nth_page(i).get_children()
                visited.append(i)
        finally:
            panel.dialog.response(Gtk.ResponseType.CLOSE)
        return False

    GLib.idle_add(visit_tabs)
    panel.settings()
    assert len(visited) == 5
    panel.destroy()

    # Check the non-docking code path even when CI only has Xvfb.
    with patch.dict(os.environ, XDG_SESSION_TYPE="wayland"):
        floating = Rail(app)
        assert not floating.docked and floating.monitor is None and floating.timer is None
        assert not floating.controller.x11 and floating.get_visible()
        floating.destroy()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as home:
        run(home)
