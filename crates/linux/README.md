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

- The visible 176×176 pet layer has an empty input region and no keyboard
  focus. A matching fully transparent input anchor receives an alpha-shaped
  pointer region. The input anchor is Overlay and the artwork is Top: this
  avoids relying on same-layer ordering or compositor sibling hit testing.
  Left drag moves only the single artwork from an immutable
  surface-local press origin; the input anchor remains stationary until
  release, when its margin commits once. No temporary preview, duplicate
  image, or visual handoff is drawn. Cancel returns the same artwork to the
  committed position.
- Right click shows an adjacent, monitor-clamped care layer. Its eight
  illustrated, named buttons and four need gauges use the shared core state.
  Restart is shown only in the terminal state, with a second explicit
  confirmation action.
- Close the care panel, hide the pet (launch Monsti again to reveal it),
  or quit via the footer icons. Neither layer takes keyboard focus.
- While hidden, no animation, active-time tick or visible sprite textures
  remain. While mapped, actual GIF frame durations drive one-shot reactions
  and idle/growth/health loops; only the current decoded clip lives in memory.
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
