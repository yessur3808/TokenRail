# TokenRail on Ubuntu

Install the Ubuntu 24.04 package with APT so GTK 3, Cairo, SVG support and
`python3-xlib` are available. Launch **TokenRail** from Applications or run
`tokenrail`. The GTK panel reads summaries and saves preferences through the
bundled Rust CLI. The ledger and meter history live under
`$XDG_DATA_HOME/tokenrail` (normally `~/.local/share/tokenrail`).

## Using the rail

- **Rail** selects the source, display, period, currency and order. Manual
  keeps ledger order. Recent prioritizes activity and Most urgent prioritizes
  the highest fraction used. Shared quotas combine matching live readings.
  Individual entries remain editable under **Models**.
- Hover or click a ring for its breakdown, reading age, reset countdown and
  predicted time to the limit when available. Predictions need sustained
  recent growth. The panel refreshes every 15 seconds outside settings.
- **Usage** shows daily tokens and costs for the selected source, including
  hidden models. Switch the chart between tokens and cost. Hover over a bar
  for its date and totals. Forecasts need three completed days with costs.
- **Style** includes Minimal view, Icons only and **Colored model icons**.
  The optional icon colors follow the selected tint. The smart orb speeds up
  with the fullest visible meter, turns amber at 80% and red at 100%.
  Disabling GTK animations keeps it still. Blur requires KWin on X11 with
  `xprop`. Other desktops use tinted or opaque backgrounds.
- Notifications are opt-in. The Rust core records crossings at 75%, 90%
  and 100% and observed account resets. All displays share one notification
  stream. Delivery requires a session bus and a desktop notification service.
  Missed banners are not replayed.

## Desktop behavior

On **X11**, drag the header grip and release near the left, right or top
edge to snap there. **Desktop** also offers an edge and position slider.
The rail folds after three seconds away. Hover over the orb to expand it.
Choose primary, follow the pointer, a preferred display, or all displays.
A disconnected preferred display falls back to primary. Display matching
uses GDK manufacturer, model and occurrence, so identical screens can swap
when reconnected. Window managers can override placement.

Fullscreen hiding uses the active window's EWMH fullscreen flag and hides
all rails together. It cannot detect borderless windows without that flag.
The optional **Ctrl+Alt+Shift+T** shortcut toggles expansion and leaves
Ubuntu's terminal shortcut free. An existing grab disables the binding.
TokenRail does not change desktop keybindings.

On **Wayland**, use the header to move the always-expanded panel.
The compositor controls placement and stacking. Automatic docking, monitor
selection, fullscreen detection and global shortcuts are unavailable.
Usage, model settings, alerts and per-ring details work independently of X11.

## Validation

From the repository root, run `cargo test --locked` and `linux/package.sh`.
With the resulting package installed and `xvfb`, `xauth`, `dbus-x11` and
`xdotool` available, run the smoke suite on a private display and bus.

```sh
xvfb-run -a dbus-run-session -- bash linux/smoke.sh
```

The suite uses temporary fixture data and synthetic input. It simulates
multiple monitors and fullscreen state. Verify physical monitor hotplug,
compositor effects and notification banners in a desktop session.
