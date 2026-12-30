#!/bin/sh
# Install only in the invoking user's home. Never requires sudo or touches autostart.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
BIN_DIR=${HOME}/.local/bin
DATA_DIR=${XDG_DATA_HOME:-"$HOME/.local/share"}
BIN=${1:-"$ROOT/target/release/monsti"}
[ -f "$BIN" ] && [ -x "$BIN" ] || { printf '%s\n' 'Build first with cargo build --release --locked -p monsti-linux.' >&2; exit 1; }
[ -f "$ROOT/assets/manifest.json" ] || { printf '%s\n' 'Assets missing.' >&2; exit 1; }
install -d "$BIN_DIR" "$DATA_DIR/monsti/assets" "$DATA_DIR/applications" "$DATA_DIR/icons/hicolor/176x176/apps"
# Copy reviewed runtime art, not development inputs or tools.
for sub in moods health growth drag actions; do
  install -d "$DATA_DIR/monsti/assets/$sub"
  cp -R "$ROOT/assets/$sub/." "$DATA_DIR/monsti/assets/$sub/"
done
install -m 0644 "$ROOT/assets/game-over.png" "$DATA_DIR/monsti/assets/game-over.png"
install -m 0644 "$ROOT/assets/manifest.json" "$DATA_DIR/monsti/assets/manifest.json"
install -m 0644 "$ROOT/packaging/monsti.png" "$DATA_DIR/icons/hicolor/176x176/apps/monsti.png"
install -m 0755 "$BIN" "$BIN_DIR/.monsti-new"
mv -f "$BIN_DIR/.monsti-new" "$BIN_DIR/monsti"
# A desktop entry needs the exact user-local executable even if PATH differs.
sed "s|^Exec=monsti$|Exec=$BIN_DIR/monsti|" "$ROOT/packaging/monsti.desktop" > "$DATA_DIR/applications/monsti.desktop"
chmod 0644 "$DATA_DIR/applications/monsti.desktop"
printf '%s\n' 'Installed Monsti for this user. Launch from the app menu or run monsti.'
