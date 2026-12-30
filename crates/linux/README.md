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
  input region and never captures keyboard focus. On DriftWM, an optional
  private local Unix socket provides only screen coordinates during an
  active left-button grab (at most 59 read-only requests/s, bounded worker).
  The real layer follows an immutable screen-space anchor; there is no
  visual handoff or extra sprite. Missing/unsupported IPC uses the standard
  Wayland fallback: a temporary blank non-input Top layer maps, the original
  is repainted with a near-transparent texture, and the temporary visual
  receives the only artwork after two paint cycles. Failed frame clocks fall
  back to release-only. No pointer polling occurs outside a drag, no shell
  subprocess/global input hook or canvas information is used. Once native
  movement starts, a failed socket holds its last confirmed absolute
  position until release rather than switching coordinate systems.
  Direction-specific wind clips only change visual expression; care and
  growth state remain unchanged, and release restores the persistent visual.
- Right click shows an adjacent, monitor-clamped care layer. Its eight
  illustrated, named buttons and four need gauges use the shared core state.
  Restart is shown only in the terminal state, with a second explicit
  confirmation action.
- After 3–7 minutes of consecutive visible healthy idle, the same native
  sprite may hop, wander or dance for up to 1.8 seconds and remain within
  60 logical pixels. The one-second existing active tick chooses a plan;
  a 33ms visual timer exists only while it moves. An explicit interaction
  cancels the motion; a new drag freezes its current visible anchor. The
  committed position is saved only on completion or explicit user movement.
  A short dance is allowed only with a fresh local MPRIS PlaybackStatus
  "Playing" hint; probe the already present session bus just before a due
  rare plan and during a dance, never fetch metadata or start playback.
  No music status requests happen while hidden, busy, or between idle windows.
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
at decoded delays, loop vs one-shot behavior, all 197 media files, terminal
state and the actual restart confirmation button, alpha input union,
native non-exclusive layer setup (if the display supports it), and menu
geometry. Idle testing advances deterministic model time in one fixture;
real pointer or MPRIS actions are not needed. For a private session bus use
`GIO_USE_VFS=local GSETTINGS_BACKEND=memory dbus-run-session -- ...`.
Unit tests cover bounded positions/frames and portable core invariants;
this does not certify physical compositor drag, click-through or
multi-output hotplug. Validate those on an actual target desktop.

No auto-start is installed by this crate.
