<div align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" width="88" height="88" alt="Veloce icon">
  <h1>Veloce</h1>
  <p><strong>A fast, GNOME-native RPM package manager for Fedora built on DNF5.</strong></p>
  <p>
    <a href="#install">Install</a> ·
    <a href="#build-from-source">Build from Source</a> ·
    <a href="ARCHITECTURE.md">Architecture</a> ·
    <a href="ROADMAP.md">Roadmap</a>
  </p>
</div>

---

Veloce is a lightweight **GTK4 + Libadwaita** frontend for Fedora's `dnf5daemon-server`, designed for users who want a clean GUI for RPM packages alongside **Bazaar** or **Warehouse** for Flatpaks.

## Highlights

- **GNOME-native & lightweight:** Written in pure Rust with GTK4, Libadwaita, and `zbus`—no Qt runtime, no Python overhead, and no always-resident background daemon.
- **RPM-only focus:** Manage **Search**, **Updates**, **Installed**, and **Repos** (including COPR repositories) without Flatpak duplication.
- **Low-noise defaults:** **Installed** focuses on user-installed packages (`reason == "user"`), and **Search** prioritizes apps and CLI tools above `-devel`, `-doc`, and shared libraries—with one-click toggles when you want all RPMs.
- **Immediate or Queue Mode:** Apply 1-click installs/removals/updates with a full dependency and disk-delta preview, or toggle **Queue Mode** to batch mixed changes into one DNF5 transaction.
- **Direct DNF5 integration:** Uses `dnf5daemon-server` (`org.rpm.dnf.v0`) with `list_fd` pipe streaming, live download progress, cancellable transactions, and native Polkit authorization.

## Install

### Option 1: GitHub Releases (Recommended)

Download the latest release tarball and checksum from the [Releases](https://github.com/dev-Aatif/Veloce/releases) page, then install for your user:

```bash
mkdir veloce-release
tar -xzf veloce-v*-linux.tar.gz -C veloce-release
cd veloce-release
./install.sh
```

> Make sure `dnf5daemon-server` is installed on Fedora (it activates on demand over D-Bus):
>
> ```bash
> sudo dnf install dnf5daemon-server
> ```

### Option 2: Build from Source

Install the Rust toolchain and GTK4 / Libadwaita development headers on Fedora:

```bash
sudo dnf install rust cargo gcc pkg-config gtk4-devel libadwaita-devel dnf5daemon-server
```

Clone the repository and run the local installer (builds in release mode and installs the binary, `.desktop` launcher, and icon to `~/.local`):

```bash
git clone https://github.com/dev-Aatif/Veloce.git
cd Veloce
bash scripts/install-local.sh
```

To run directly during development without installing:

```bash
cargo test
cargo run
```

## Updating Veloce

When installed in a user-writable location (such as `~/.local/bin/veloce`), Veloce can check [GitHub Releases](https://github.com/dev-Aatif/Veloce/releases) automatically on startup (configurable in **Preferences**) or manually from **☰ → Check for Veloce Updates**, verify the `.sha256` checksum, and update in place.

### Optional: Update Notifications

Open **☰ → Preferences → Update Notifications** and choose **Once a day**, **Once a week**, or **Once a month** (default: **Off**). Veloce installs a `systemd --user` timer that runs a small `dnf5 check-update` script in the background and sends a desktop notification (with an **Open Veloce** button where supported) when updates are available. Nothing stays resident, and choosing **Off** removes the timer and script again.

Requires `systemd --user` and `notify-send` (`libnotify`). Files managed by Veloce: `~/.config/systemd/user/veloce-update-check.{service,timer}` and `~/.local/share/veloce/veloce-check-updates.sh`.

## Documentation & License

- [Architecture](ARCHITECTURE.md) — Threading model, `dnf5daemon` D-Bus protocol, and ranking/queue rules.
- [Roadmap](ROADMAP.md) — Release channel strategy (`GitHub Releases`, `Fedora COPR`) and upcoming milestones.
- Licensed under **GPL-3.0-or-later**.
