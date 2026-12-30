# Native Linux adapter

Monsti uses GTK 4 and `gtk4-layer-shell` with a compositor implementing
`wlr-layer-shell`. It does not depend on a particular window manager,
desktop configuration, network, model, global input listener, or daemon.
GNOME's Wayland compositor does not expose this protocol; the app does not
fall back to an intrusive always-on-top normal window.

## Build and run

Use Rust 1.88+ with GTK 4 and GTK 4 layer-shell development libraries
available to pkg-config. From the standalone workspace:

```sh
cargo build --release --locked -p monsti-linux
cargo test --release --locked --workspace
target/release/monsti --assets assets
```

The packaged binary also discovers `$XDG_DATA_HOME/monsti/assets` (defaults
to `~/.local/share/monsti/assets`) and standard system share directories. No
absolute development paths are embedded in the package manifest.

## Interaction

- At rest one interactive 176×176 Overlay pet layer receives an alpha-shaped
  input region and never captures keyboard focus. While dragging, the
  original surface remains stationary and a temporary blank, input-transparent
  Top layer maps. The original picture is replaced by a real near-transparent full-size texture
  after that map; two paint cycles and explicit redraws precede the temporary
  artwork. If the frame clock stalls, the current drag falls back to release-only.
  Only one picture owns visible artwork. On release the temporary image is
  cleared and its layer destroyed; the exact final cumulative position is
  committed once to the real surface. Cancel restores the original position.
- Right click shows an adjacent, monitor-clamped care layer. Its eight
  illustrated, named buttons and four need gauges use the shared core state.
  Restart is shown only in the terminal state, with a second explicit
  confirmation action.
- Close the care panel, hide the pet (launch Monsti again to reveal it),
  or quit via the footer icons. Neither layer takes keyboard focus.
- While hidden, no animation, active-time tick or visible sprite textures
  remain. While mapped, actual GIF frame durations drive one-shot reactions
  and idle/health loops; growth phases are stable single-frame PNGs. The final leaf animation plays once on the qualifying stage-advance and returns to healthy idle; only the current decoded clip lives in memory.
  Active seconds exclude large scheduler gaps rather than inferring offline
  neglect. State and position persist locally under XDG state. Corrupt game
  state is reported without replacing it.

## Regression tests

`monsti --assets assets --smoke` requires a GTK display but never maps a
window or writes to user state. It exercises the real frame-advance routine
at decoded delays, loop vs one-shot behavior, all 129 media files, terminal
state and the actual restart confirmation button, alpha input union,
native non-exclusive layer setup (if the display supports it), and menu
geometry. For a private session bus use
`GIO_USE_VFS=local GSETTINGS_BACKEND=memory dbus-run-session -- ...`.
Unit tests cover bounded positions/frames and portable core invariants;
this does not certify physical compositor drag, click-through or
multi-output hotplug. Validate those on an actual target desktop.

No auto-start is installed by this crate.
