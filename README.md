# Veloce

A fast, clean **GTK4 + Libadwaita** RPM package manager for Fedora built in Rust on top of **`dnf5daemon-server`**, designed to sit cleanly alongside **Bazaar** and **Warehouse** on GNOME.

## Design Goals

- **GNOME-native & bloat-free:** Pure Rust + GTK4 + Libadwaita + `zbus`. Zero Qt dependencies, zero Python runtime overhead, and no Flatpak duplication.
- **Warehouse/Bazaar ergonomics:** Top `AdwViewSwitcher` tabs (`Search`, `Updates`, `Installed`, `Repos`) + push `AdwNavigationPage` package details.
- **Low-noise defaults:**
  - **Installed** defaults to user-installed packages (`reason == "user"`), hiding auto-pulled library dependencies behind a toggle.
  - **Search** ranks applications and CLI tools above `-devel`, `-doc`, and shared library packages, with an **All RPMs** toggle when you need them.
- **Hybrid workflow:** Immediate 1-click install/remove with a dependency-preview confirmation dialog by default, plus a toggleable **Queue Mode** to batch mixed installs/removals/upgrades into a single transaction.
- **DNF5-native backend:** Communicates with `dnf5daemon-server` over D-Bus (`org.rpm.dnf.v0`) using `list_fd` pipe streaming for large package queries, structured progress signals, and built-in Polkit authorization.

## Fedora System Prerequisites

Install the Rust toolchain and GTK4/Libadwaita development headers:

```bash
sudo dnf install rust cargo gcc pkg-config gtk4-devel libadwaita-devel dnf5daemon-server
```

Make sure `dnf5daemon-server` is available (it activates on-demand via D-Bus on Fedora):

```bash
systemctl status dnf5daemon-server || true
```

## Build & Run

```bash
cargo check
cargo test
cargo run
```

## Install Locally (Desktop Entry & Icon)

```bash
bash scripts/install-local.sh
```

## Self-Updating Veloce

Veloce checks `dev-Aatif/Veloce` on GitHub Releases (customizable via `VELOCE_UPDATE_REPO=owner/repo`) on startup (toggleable in **Preferences**) or manually via **☰ → Check for Veloce Updates**. When installed in a user-writable path such as `~/.local/bin/veloce`, Veloce can verify the `.sha256` checksum, replace the binary in place, and restart automatically.

## Packaging & Releasing

Build a release tarball + SHA-256 checksum in `dist/`:

```bash
bash scripts/package-release.sh
```

Pushing a version tag (`v*`) triggers [`.github/workflows/release.yml`](.github/workflows/release.yml) to test, package, and attach the Fedora release archive to GitHub Releases.

## Optional: Lightweight Update Notification Timer

Copy the user systemd units in `data/systemd/` to get periodic desktop notifications when RPM updates are available—without running a background store daemon:

```bash
mkdir -p ~/.config/systemd/user ~/.local/bin
cp scripts/veloce-check-updates.sh ~/.local/bin/veloce-check-updates
chmod +x ~/.local/bin/veloce-check-updates
cp data/systemd/veloce-update-check.{service,timer} ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now veloce-update-check.timer
```

## Project Layout

- `src/model.rs` — Package/Repo domain models, smart noise filtering, search ranking, and queue state (+ unit tests).
- `src/dbus/mod.rs` — `zbus` proxy definitions matching `/usr/share/dbus-1/interfaces/org.rpm.dnf.v0.*.xml`.
- `src/backend.rs` — Async Tokio worker managing the `dnf5daemon` session, `list_fd` JSON pipe streaming, transaction resolution/execution, and `pkexec dnf5 copr`.
- `src/updater.rs` — GitHub Releases update checker, SHA-256 verification, and atomic user-binary replacement.
- `src/ui/` — Libadwaita UI (`VeloceWindow`, `PackageRow`, `DetailPage`, `TransactionDialog`).
- `ARCHITECTURE.md` — Full architecture and D-Bus flow documentation.
