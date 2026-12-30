# Monsti 🌱

![Five stages of Monsti growth](docs/growth.png)

![Illustrated care controls](docs/care-icons.png)

A little plant that lives on your Linux desktop. Water it, give it light, play with it, and watch a tiny variegated Monstera grow into five leaves. Look after it: missed care turns one leaf yellow; continued neglect makes it fall.

Monsti is offline and visual-first: hold the left mouse button to move your pet, right-click for illustrated care controls. No AI, telemetry, account, global key monitoring or network access. The portable Rust core is independent of the Linux adapter; other platforms are not part of this initial release.

## Development

The Linux adapter targets Wayland compositors with the `wlr-layer-shell` protocol. GNOME Wayland and other compositors without this protocol are not supported by this adapter. See `specs/product.md` for the care and growth contract.

### Build and install

Requires Rust 1.88 or newer, GTK 4.6 or newer, gtk4-layer-shell, and pkg-config. On Debian 13, the development packages are `libgtk-4-dev`, `libgtk4-layer-shell-dev`, and `pkg-config`. Other distributions may name their equivalent packages differently. The app does not require Python at runtime.

```sh
cargo test --locked
cargo build --release --locked -p monsti-linux
./scripts/install-user.sh
```

The installer is user-local and does not change autostart. Launch Monsti from the application menu or `~/.local/bin/monsti`. To quit, open the care menu and select its exit icon. Saves live under the XDG state directory, outside the repository. No existing save is removed by installing an update.

- Source: Rust workspace, with separate core and native Linux adapter.
- Art: original generated-for-project illustrations and custom animation assets; see `docs/assets.md` for provenance and license.
- License: MIT. Please retain the notice when redistributing.

## Status

**Early alpha.** Tested on Debian 13 with a layer-shell compositor. The Rust workspace passes 15 tests and the native GTK fixture decodes all 129 media files, checks animation timing, and verifies the reset confirmation. A live single-process pet has been observed on DriftWM; the current candidate uses one interactive sprite at rest and exclusive artwork transfer during live drag, committing the cumulative position once on release. Physical acceptance of this revised interaction is pending. Manual pointer behavior on other compositors, multi-monitor hotplug and macOS are not yet certified. No autostart is installed.

Developer context is searchable offline: see `knowledge/README.md` (stdlib-only retrieval, not part of the application runtime).
