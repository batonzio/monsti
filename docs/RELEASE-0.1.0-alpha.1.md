# Monsti v0.1.0-alpha.1

First public alpha for Linux Wayland compositors with layer-shell. The standalone Rust core and native GTK adapter share no application services or private data. The five growth stages, 16 moods, health and unfolding transitions, and eight visual care controls are included.

Test evidence: 15 Rust workspace tests, 9 documentation retrieval tests, native unmapped GTK smoke covering all 129 media files, single-sprite drag coordinate regression, animation timing, reset control and alpha hit regions. The desktop process was observed on Debian 13/DriftWM and the previous drag correction was physically confirmed. The latest visual-layer simplification awaits broad desktop acceptance. No X11/GNOME/macOS universal compatibility claim.

The Linux x86_64 archive is built on Debian 13 and dynamically links GTK4 and gtk4-layer-shell. Install for the current user with `./scripts/install-user.sh ./monsti`; no sudo or autostart. Source users can build from the locked Cargo workspace. Uninstall by closing Monsti, removing its binary, launcher and `$XDG_DATA_HOME/monsti/assets`; keep the XDG state directory if you wish to preserve the pet. No telemetry or online functionality.
