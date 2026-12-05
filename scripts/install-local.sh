#!/usr/bin/env bash
set -euo pipefail

# Build and install Veloce, desktop entry, and icon for the current user.
root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root_dir"

cargo build --release --locked

bin_dir="${HOME}/.local/bin"
data_home="${XDG_DATA_HOME:-${HOME}/.local/share}"
apps_dir="${data_home}/applications"
hicolor_dir="${data_home}/icons/hicolor"
icon_dir="${hicolor_dir}/scalable/apps"

mkdir -p "$bin_dir" "$apps_dir" "$icon_dir"
install -m 0755 "target/release/veloce" "${bin_dir}/veloce"
sed "s|^Exec=.*|Exec=${bin_dir}/veloce|" "data/io.github.veloce.App.desktop" >"${apps_dir}/io.github.veloce.App.desktop"
chmod 0644 "${apps_dir}/io.github.veloce.App.desktop"
install -m 0644 "data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" "${icon_dir}/io.github.veloce.App.svg"

if [[ ! -f "${hicolor_dir}/index.theme" && -f "/usr/share/icons/hicolor/index.theme" ]]; then
    install -m 0644 "/usr/share/icons/hicolor/index.theme" "${hicolor_dir}/index.theme"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$apps_dir" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$hicolor_dir" || true
fi
touch "$hicolor_dir" || true

echo "Installed Veloce to ${bin_dir}/veloce"
