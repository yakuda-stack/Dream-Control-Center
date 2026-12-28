#!/bin/sh
set -eu

name=dream-control-center
folder=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/$name.desktop
icon=$data/icons/hicolor/scalable/apps/$name.svg

if [ "${1:-}" = remove ]; then
    rm -f "$entry" "$icon"
    echo "Removed: $entry"
    exit 0
fi

program=$folder/target/release/$name
[ -x "$program" ] || { echo "Please build first: cargo build --release" >&2; exit 1; }

mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
cp "$folder/packaging/$name.svg" "$icon"
sed "s|^Exec=.*|Exec=\"$program\"|" "$folder/packaging/$name.desktop" > "$entry"
command -v kbuildsycoca6 >/dev/null && kbuildsycoca6 >/dev/null 2>&1 || true
echo "Installed: $entry"
