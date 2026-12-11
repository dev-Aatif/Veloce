#!/usr/bin/env bash
set -euo pipefail

# Package a release tarball + SHA-256 checksum in dist/ for GitHub Releases.
root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root_dir"

version="$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)"
arch="$(uname -m)"
archive_name="veloce-v${version}-${arch}-linux.tar.gz"

cargo build --release --locked

stage_dir="$(mktemp -d)"
trap 'rm -rf "$stage_dir"' EXIT

mkdir -p "${stage_dir}/data/icons/hicolor/scalable/apps" "${stage_dir}/data/systemd" "${stage_dir}/scripts" dist
install -m 0755 "target/release/veloce" "${stage_dir}/veloce"
install -m 0644 "data/io.github.veloce.App.desktop" "${stage_dir}/data/io.github.veloce.App.desktop"
install -m 0644 "data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" \
    "${stage_dir}/data/icons/hicolor/scalable/apps/io.github.veloce.App.svg"
install -m 0755 "scripts/veloce-check-updates.sh" "${stage_dir}/scripts/veloce-check-updates.sh"
install -m 0644 "data/systemd/veloce-update-check.service" "${stage_dir}/data/systemd/veloce-update-check.service"
install -m 0644 "data/systemd/veloce-update-check.timer" "${stage_dir}/data/systemd/veloce-update-check.timer"
install -m 0644 "LICENSE" "${stage_dir}/LICENSE"
install -m 0644 "README.md" "${stage_dir}/README.md"

cat >"${stage_dir}/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin_dir="${HOME}/.local/bin"
data_home="${XDG_DATA_HOME:-${HOME}/.local/share}"
apps_dir="${data_home}/applications"
hicolor_dir="${data_home}/icons/hicolor"
icon_dir="${hicolor_dir}/scalable/apps"

mkdir -p "$bin_dir" "$apps_dir" "$icon_dir"
install -m 0755 "${here}/veloce" "${bin_dir}/veloce"
sed "s|^Exec=.*|Exec=${bin_dir}/veloce|" "${here}/data/io.github.veloce.App.desktop" >"${apps_dir}/io.github.veloce.App.desktop"
chmod 0644 "${apps_dir}/io.github.veloce.App.desktop"
install -m 0644 "${here}/data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" "${icon_dir}/io.github.veloce.App.svg"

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
EOF
chmod 0755 "${stage_dir}/install.sh"

tar -C "$stage_dir" -czf "dist/${archive_name}" .
(cd dist && sha256sum "${archive_name}" > "${archive_name}.sha256")

echo "Created dist/${archive_name} and dist/${archive_name}.sha256"
