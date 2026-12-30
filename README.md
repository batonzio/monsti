# Monsti 🌱

A little plant that lives on your Linux desktop. Water it, give it light, play with it, and watch a tiny variegated Monstera grow into five leaves. Look after it: missed care turns one leaf yellow; continued neglect makes it fall.

Monsti is offline and visual-first: hold the left mouse button to move your pet, right-click for illustrated care controls. No AI, telemetry, account, global key monitoring or network access. The portable Rust core is independent of the Linux adapter; other platforms are not part of this initial release.

## Development

The Linux adapter targets Wayland compositors with the `wlr-layer-shell` protocol. GNOME Wayland and other compositors without this protocol are not supported by this adapter. Build and runtime requirements will be checked against the actual release. See `specs/product.md` for the care and growth contract.

- Source: Rust workspace, with separate core and native Linux adapter.
- Art: original generated-for-project illustrations and custom animation assets; see `docs/assets.md` for provenance and license.
- License: MIT. Please retain the notice when redistributing.

## Status

Development release. Test and platform support are described in the release notes rather than assumed.
