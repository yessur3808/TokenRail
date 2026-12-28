#!/usr/bin/env bash
# Run in an isolated X display with the package installed.
set -euo pipefail
export HOME="$(mktemp -d)"
export XDG_DATA_HOME="$HOME/data" XDG_CONFIG_HOME="$HOME/config"
unset TOKENRAIL_HOME
export GDK_BACKEND=x11 XDG_SESSION_TYPE=x11 NO_AT_BRIDGE=1
mkdir -p "$HOME/.claude/projects/demo"
printf '{"type":"assistant","timestamp":"%s","message":{"id":"ci1","model":"claude-smoke","usage":{"input_tokens":1000,"output_tokens":250,"cache_read_input_tokens":300}}}\n' "$(date -u +%FT%TZ)" > "$HOME/.claude/projects/demo/test.jsonl"
tokenrail >"$HOME/app.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; cat "$HOME/app.log"; rm -r "$HOME"' EXIT
timeout 12 xdotool search --sync --onlyvisible --name '^TokenRail$'
for n in {1..20}; do
    if tokenrail status | grep -q '1550 tokens'; then break; fi
    sleep .5
done
tokenrail status | grep '1550 tokens'
test -e "$XDG_DATA_HOME/tokenrail/usage.json"
tokenrail desktop-data | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["rows"][0]["total"]==1550 and d["settings"]["minimal"]'
# Exercise the collapsed animation and the return to the expanded panel.
xdotool mousemove 20 20
wid=$(xdotool search --onlyvisible --name '^TokenRail$' | head -1)
width() { xdotool getwindowgeometry --shell "$wid" | sed -n 's/^WIDTH=//p'; }
for n in {1..14}; do
    if (( $(width) <= 40 )); then break; fi
    sleep .5
done
(( $(width) <= 40 ))
xdotool mousemove --window "$wid" 8 32
sleep .6
(( $(width) > 40 ))
tokenrail desktop-data | python3 -c 'import json,sys; a=json.load(sys.stdin)["settings"]["appearance"]; assert a["tint"] == "System" and a["blur"] == 80 and not a["colored_icons"]'
# Exercise live theme notifications without changing the runner's desktop.
GSETTINGS_BACKEND=memory /usr/bin/python3 -I - /usr/bin/tokenrail <<'PYTHON'
import sys
sys.path.insert(0, "/usr/share/tokenrail")
import cairo
from rail import Gtk, Rail, ORB_DARK, ORB_LIGHT, meter_color, ICONS, ICON_COLORS, GdkPixbuf, draw_glyph
for icon in ICON_COLORS:
    glyph = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(ICONS / (icon + ".svg")), 23, 23, True)
    frames = set()
    for light in (False, True):
        for colored in (False, True):
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 46, 46)
            draw_glyph(cairo.Context(surface), glyph, icon, light, colored)
            frames.add(bytes(surface.get_data()))
    assert len(frames) == 4, icon
for light, palette in [(False, ORB_DARK), (True, ORB_LIGHT)]:
    for i, hue in enumerate(palette):
        assert meter_color(i / 2, light) == tuple((hue >> shift) & 255 for shift in (16, 8, 0))
app = Gtk.Application()
app.register(None)
panel = Rail(app)
def prefer(dark):
    if panel.desktop:
        panel.desktop.set_string("color-scheme", "prefer-dark" if dark else "prefer-light")
    else:
        panel.get_settings().set_property("gtk-theme-name", "Adwaita")
        panel.get_settings().set_property("gtk-application-prefer-dark-theme", dark)
def orb_frame():
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, 28, 28)
    panel.draw_orb(cairo.Context(surface), 14, 14, 28, 1., animate=False)
    image = bytes(surface.get_data())
    assert any(image)
    return image
prefer(True)
assert not panel.light
dark_frame = orb_frame()
prefer(False)
assert panel.light
light_frame = orb_frame()
assert dark_frame != light_frame
panel.preview = dict(panel.data["settings"]["appearance"], tint="Dark")
panel.update_glass()
assert not panel.light
panel.preview["tint"] = "Light"
panel.update_glass()
prefer(True)
assert panel.light
assert orb_frame() == light_frame
panel.destroy()
PYTHON
echo '{"appearance":{"tint":"Light","glass":false,"transparency":38,"blur":0}}' | tokenrail desktop-data apply >/dev/null
tokenrail desktop-data | python3 -c 'import json,sys; assert json.load(sys.stdin)["settings"]["appearance"] == dict(tint="Light",glass=False,transparency=38,blur=0,colored_icons=False)'
echo '{"appearance":{"colored_icons":true}}' | tokenrail desktop-data apply >/dev/null
tokenrail desktop-data | python3 -c 'import json,sys; assert json.load(sys.stdin)["settings"]["appearance"]["colored_icons"]'
echo '{"minimal":false}' | tokenrail desktop-data apply >/dev/null
echo '{"visibility":{"name":"claude-smoke","show":false}}' | tokenrail desktop-data apply | python3 -c 'import json,sys; d=json.load(sys.stdin); assert not d["rows"] and not d["settings"]["minimal"]'
tokenrail status --verbose | grep 'hidden'
echo '{"source":"Manual"}' | tokenrail desktop-data apply >/dev/null
echo '{"edit":{"name":null,"fields":["Budget trial","5","0","0","0","0","0","0","0","1.25"]}}' | tokenrail desktop-data apply | python3 -c 'import json,sys; d=json.load(sys.stdin); row=d["rows"][0]; assert row["value"] == "25%" and row["caption"] == "Budget" and row["has_meter"]'
echo '{"source":"Live"}' | tokenrail desktop-data apply | python3 -c 'import json,sys; assert not json.load(sys.stdin)["rows"]'
kill -0 "$pid"
if grep -E 'Traceback|CRITICAL' "$HOME/app.log"; then exit 1; fi
GSETTINGS_BACKEND=memory /usr/bin/python3 -I "$(dirname "$0")/test_desktop.py" /usr/bin/tokenrail 2>"$HOME/desktop.log" || {
    cat "$HOME/desktop.log"
    exit 1
}
cat "$HOME/desktop.log"
if grep -E 'Traceback|CRITICAL' "$HOME/desktop.log"; then exit 1; fi
