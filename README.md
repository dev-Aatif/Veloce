<div align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" width="88" height="88" alt="Veloce icon">
  <h1>Veloce</h1>
  <p><strong>A fast, clean GTK4/Libadwaita front end for DNF5 — manage Fedora RPMs without store noise.</strong></p>
  <p>
    <a href="#screenshots">Screenshots</a> ·
    <a href="#how-veloce-compares">Compare</a> ·
    <a href="#install">Install</a> ·
    <a href="#build-from-source">Build from Source</a> ·
    <a href="ROADMAP.md">Roadmap</a>
  </p>
  <p><em>Early Beta · Fedora 43 and newer · Contributions welcome</em></p>
</div>

<p align="center">
  <img src="docs/screenshots/01-search.png" width="820" alt="Veloce Search tab showing Queue Mode and All RPMs toggle">
</p>

---

Veloce is a lightweight **GTK4 + Libadwaita** GUI for Fedora's `dnf5daemon-server`, built for people who want fast, transparent RPM management alongside **Bazaar** or **Warehouse** for Flatpaks.

> **Early Beta Notice:** Veloce performs real system package operations (`install`, `remove`, `upgrade`, `copr`) via `dnf5daemon-server` and Polkit. Always review the dependency & disk-delta preview dialog before confirming changes, and please [report any issues](https://github.com/dev-Aatif/Veloce/issues/new/choose).

## Highlights

- **GNOME-native & lightweight:** Written in Rust with GTK4, Libadwaita, and `zbus`—no Qt runtime, no Python overhead, and no always-resident background daemon.
- **RPM-only focus:** Manage **Search**, **Updates**, **Installed**, and **Repos** (including COPR repositories) without Flatpak duplication.
- **Low-noise defaults:** **Installed** focuses on user-installed packages (`reason == "user"`), and **Search** prioritizes apps and CLI tools above `-devel`, `-doc`, and shared libraries—with one-click toggles when you want all RPMs.
- **Immediate or Queue Mode:** Apply 1-click installs/removals/updates with a full dependency and disk-delta preview, or toggle **Queue Mode** to batch mixed changes into one DNF5 transaction.
- **Terminal-friendly:** Copy ready-to-run `dnf5` / `rpm` commands (`info`, `check-update`, `repoquery`, `install`, `remove`) directly from any package's detail page.
- **Direct DNF5 integration:** Uses `dnf5daemon-server` (`org.rpm.dnf.v0`) with `list_fd` pipe streaming, live download progress, cancellable transactions, and native Polkit authorization.

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/02-updates.png" alt="Updates tab"><br>
      <sub><b>Updates</b> — Available RPM updates &amp; 1-click Update All</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/03-installed.png" alt="Installed tab"><br>
      <sub><b>Installed</b> — Fast filtering with User-installed toggle</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/04-repos.png" alt="Repos tab"><br>
      <sub><b>Repos</b> — Enable/disable repos &amp; manage COPRs</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/05-preferences.png" alt="Preferences dialog"><br>
      <sub><b>Preferences</b> — Defaults, queue mode &amp; update notifications</sub>
    </td>
  </tr>
</table>

## How Veloce Compares

| | **Veloce** | **GNOME Software** | **dnfdragora** |
| :--- | :--- | :--- | :--- |
| **UI toolkit** | GTK4 + Libadwaita (Rust) | GTK4 + Libadwaita (C) | LibYUI (GTK / Qt / ncurses) |
| **Scope** | RPMs &amp; DNF5 repos only | Flatpaks, RPMs, firmware | RPMs only |
| **Resident daemon** | No (D-Bus on demand) | Yes (`gnome-software`) | No |
| **Batch / Queue Mode** | Yes | No | Yes |
| **COPR management** | Built-in (`owner/project`) | No | No |
| **Best for** | Clean, fast DNF5 RPM GUI | All-in-one software store | Legacy multi-DE RPM tables |

### What Veloce Will Not Do

- **No Flatpak / Snap management:** Better handled by dedicated GNOME apps like **Bazaar** and **Warehouse**.
- **No app-store bloat:** No user reviews, star ratings, editorial banners, or screenshot carousels.
- **No always-resident background daemon:** `dnf5daemon-server` activates on demand over D-Bus.

## Install

**Requirements:** Fedora **43 or newer** with `dnf5daemon-server` (installed automatically when installing via COPR).

### Option 1: Fedora COPR (Recommended)

Install native `.rpm` packages directly from the [gumzilla/veloce](https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/) COPR repository (built for Fedora 43, 44, and 45 on `x86_64` and `aarch64`):

```bash
sudo dnf copr enable gumzilla/veloce
sudo dnf install veloce
```

Updates arrive automatically alongside your regular `dnf upgrade` / Veloce updates.

### Option 2: GitHub Releases (Prebuilt Tarball)

Requires `dnf5daemon-server` installed:

```bash
sudo dnf install dnf5daemon-server
```

Download the latest `veloce-v*-linux.tar.gz`, `.sha256`, and `.minisig` from the [Releases](https://github.com/dev-Aatif/Veloce/releases) page.

*(Optional, recommended)* Verify the signature and checksum before extracting:

```bash
# Public key: RWSYiz16jlKKWpvOcp7k1XyQQlGIsL83wyrRbRApZ3eobe2jnZdAFiKo
minisign -Vm veloce-v*-linux.tar.gz -P RWSYiz16jlKKWpvOcp7k1XyQQlGIsL83wyrRbRApZ3eobe2jnZdAFiKo
sha256sum -c veloce-v*-linux.tar.gz.sha256
```

Extract and install for your user (`~/.local/bin/veloce`):

```bash
mkdir veloce-release
tar -xzf veloce-v*-linux.tar.gz -C veloce-release
cd veloce-release
./install.sh
```

> **Note:** Prebuilt tarballs are compiled on Fedora 43. If you hit a library mismatch on a newer Fedora release—or prefer native system updates—use **Fedora COPR** or **Build from Source**.

### Option 3: Build from Source

Install the Rust toolchain and GTK4 / Libadwaita development headers on Fedora:

```bash
sudo dnf install rust cargo gcc pkg-config gtk4-devel libadwaita-devel dnf5daemon-server
```

Clone the repository and run the local installer (builds with `--locked` in release mode and installs the binary, `.desktop` launcher, and icon to `~/.local`):

```bash
git clone https://github.com/dev-Aatif/Veloce.git
cd Veloce
bash scripts/install-local.sh
```

To run directly during development without installing:

```bash
cargo test --locked
cargo run
```

## Updating Veloce

- **Fedora COPR installs:** Managed natively by DNF (`sudo dnf upgrade` or through Veloce's **Updates** tab). The built-in GitHub self-updater is compiled out (`--no-default-features`) so `dnf5` owns upgrades cleanly.
- **GitHub Releases / source installs:** When installed in a user-writable location (such as `~/.local/bin/veloce`), Veloce can check [GitHub Releases](https://github.com/dev-Aatif/Veloce/releases) automatically on startup (enabled by default; toggleable in **Preferences**) or manually from **☰ → Check for Veloce Updates**. Before replacing the binary, Veloce verifies both the **SHA-256 checksum** and the **minisign signature** using the embedded public key.

### Optional: Update Notifications

Open **☰ → Preferences → Update Notifications** and choose **Once a day**, **Once a week**, or **Once a month** (default: **Off**). Veloce installs a `systemd --user` timer that runs a small `dnf5 check-update` script in the background and sends a desktop notification (with an **Open Veloce** button where supported) when updates are available. Nothing stays resident, and choosing **Off** removes the timer and script again.

Requires `systemd --user` and `notify-send` (`libnotify`). Files managed by Veloce: `~/.config/systemd/user/veloce-update-check.{service,timer}` and `~/.local/share/veloce/veloce-check-updates.sh`.

## Contributing, Security & Documentation

- [Contributing Guide](CONTRIBUTING.md) — How to report bugs, run checks, and submit PRs.
- [Security Policy](SECURITY.md) — Vulnerability reporting and release signing details.
- [Architecture](ARCHITECTURE.md) — Threading model, `dnf5daemon` D-Bus protocol, and ranking/queue rules.
- [Roadmap](ROADMAP.md) — Release channel strategy (`GitHub Releases`, `Fedora COPR`) and upcoming milestones.
- Licensed under **GPL-3.0-or-later**.
