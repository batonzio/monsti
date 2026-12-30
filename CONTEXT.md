# Monsti context

A small Thai Constellation Monstera in a blue pot lives on the desktop. Care makes it grow from one leaf to five. Neglect is a reversible warning until a leaf sheds; losing the only leaf ends the run. The player supplies real care, not repeated empty clicks.

- `crates/core/` : portable Rust state machine; no windowing or network APIs.
- `crates/linux/` : transparent, draggable Linux Wayland layer-shell surface and icon menu.
- `assets/` : standalone authored illustrations and animation assets; manifest is the visual contract.
- `specs/` : authoritative requirements and test expectations.
- `knowledge/` : local documentation lookup index, separate from runtime state.

No existing desktop shell, service or project is required by Monsti. A future macOS adapter can reuse the core and assets without reimplementing care rules.
