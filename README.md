<div align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.veloce.App.svg" width="88" height="88" alt="Veloce icon">
  <h1>Veloce</h1>
  <p><strong>A fast, GNOME-native GTK4/Libadwaita front end for Fedora DNF5.</strong><br>
  Manage RPM packages and repositories without app-store noise.</p>

  <p>
    <a href="https://github.com/dev-Aatif/Veloce/actions/workflows/ci.yml"><img src="https://github.com/dev-Aatif/Veloce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
    <a href="https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/"><img src="https://img.shields.io/badge/Fedora%20COPR-gumzilla%2Fveloce-51A2DA?logo=fedora&logoColor=white" alt="Fedora COPR"></a>
    <img src="https://img.shields.io/badge/Fedora-43%2B-294172?logo=fedora&logoColor=white" alt="Fedora 43+">
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="GPL-3.0-or-later"></a>
  </p>

  <p>
    <a href="#install">Install</a> ·
    <a href="#highlights">Highlights</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#how-veloce-compares">Compare</a> ·
    <a href="#build-from-source">Build</a> ·
    <a href="ROADMAP.md">Roadmap</a>
  </p>
</div>

<p align="center">
  <img src="docs/screenshots/01-search.png" width="820" alt="Veloce Search view showing Queue Mode and All RPMs toggle">
</p>

Veloce is a lightweight **GTK4 + Libadwaita** GUI for Fedora's `dnf5daemon-server`, built in Rust for users who want fast, transparent RPM management alongside **Bazaar** or **Warehouse** for Flatpaks.

> [!NOTE]
> Veloce is in active beta and performs real system package operations (`install`, `remove`, `upgrade`, `copr`) via `dnf5daemon-server` and Polkit. Always review the dependency and disk-delta preview before confirming changes, and please [report any issues](https://github.com/dev-Aatif/Veloce/issues/new/choose).

---

## Install

Requires **Fedora 43 or newer** (`x86_64` or `aarch64`).

### Fedora COPR *(Recommended)*

```bash
sudo dnf copr enable gumzilla/veloce
sudo dnf install veloce
```

Packages are built natively for Fedora 43, 44, and 45 via [gumzilla/veloce](https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/), with updates delivered alongside `dnf upgrade` or inside Veloce's **Updates** tab.

> [!TIP]
> Prebuilt GitHub Release tarballs (`v0.1.0`–`v0.1.4`) are retired. Fedora COPR is the sole binary release channel so updates remain signed and managed natively by `dnf5`.

---

## Highlights

- **GNOME-native & lean:** Rust + GTK4 + Libadwaita + `zbus`. No Qt runtime, no Python wrapper, and no always-resident background daemon.
- **RPM-only clarity:** Focused tabs for **Search**, **Updates**, **Installed**, and **Repos** (including one-line `owner/project` COPR management).
- **Low-noise defaults:** **Updates** defaults to main packages (updating them automatically pulls in related sub-packages), **Installed** filters to user-installed RPMs (`reason == "user"`), and **Search** prioritizes real apps and CLI tools over `-devel`, `-doc`, and library packages—each one toggle away from showing everything.
- **1-click or keyboard-fast Queue Mode:** Apply individual changes immediately or toggle **Queue Mode** (`Ctrl+Shift+Q`) to batch mixed installs, upgrades, and removals using `j`/`k`, `Space`/`x`, `Shift+Up`/`Down`, `Ctrl+Shift+A` (**Queue Visible**), and `Ctrl+Enter` with full dependency and disk-delta previews.
- **Terminal-friendly:** Copy ready-to-run `dnf5` and `rpm` commands (`info`, `check-update`, `repoquery`, `install`, `remove`) directly from any package detail page.
- **Direct DNF5 D-Bus integration:** Streams package metadata over `list_fd` pipes with live download progress, cancellable downloads, GPG key prompts, and native Polkit authorization.

### What Veloce Intentionally Skips

- **No Flatpak or Snap support** — best handled by dedicated tools like **Bazaar** and **Warehouse**.
- **No app-store clutter** — no star ratings, user reviews, editorial banners, or screenshot carousels.
- **No resident background daemon** — `dnf5daemon-server` activates on demand over D-Bus.

---

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/02-updates.png" alt="Updates tab"><br>
      <sub><b>Updates</b> — Filterable updates, Queue Mode &amp; 1-click Update All</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/03-installed.png" alt="Installed tab"><br>
      <sub><b>Installed</b> — Instant filtering &amp; User-installed toggle</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/04-repos.png" alt="Repos tab"><br>
      <sub><b>Repos</b> — DNF repo toggles &amp; COPR management</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/05-preferences.png" alt="Preferences dialog"><br>
      <sub><b>Preferences</b> — Defaults, queue mode &amp; update alerts</sub>
    </td>
  </tr>
</table>

---

## How Veloce Compares

| | **Veloce** | **GNOME Software** | **dnfdragora** |
| :--- | :--- | :--- | :--- |
| **UI toolkit** | GTK4 + Libadwaita (Rust) | GTK4 + Libadwaita (C) | LibYUI (GTK / Qt / ncurses) |
| **Scope** | RPMs &amp; DNF5 repos | Flatpaks, RPMs, firmware | RPMs only |
| **Resident daemon** | No (D-Bus on demand) | Yes (`gnome-software`) | No |
| **Queue / Batch Mode** | Yes | No | Yes |
| **COPR management** | Built-in (`owner/project`) | No | No |
| **Best for** | Fast, clean DNF5 RPM GUI | All-in-one software store | Legacy multi-DE tables |

---

## Optional Update Notifications

Open **☰ → Preferences → Update Notifications** and pick **Once a day**, **Once a week**, or **Once a month** (default: **Off**). Veloce configures a lightweight `systemd --user` timer (`dnf5 check-update` + `notify-send`) that alerts you when updates are ready without keeping anything running in memory.

<details>
<summary>Details: files &amp; dependencies used by update notifications</summary>

- **Dependencies:** `systemd --user` and `notify-send` (`libnotify`)
- **Managed files:**
  - `~/.config/systemd/user/veloce-update-check.service`
  - `~/.config/systemd/user/veloce-update-check.timer`
  - `~/.local/share/veloce/veloce-check-updates.sh`
- Selecting **Off** cleanly stops the timer and removes those files.

</details>

---

## Build from Source

Install the Rust toolchain and GTK4 / Libadwaita development headers:

```bash
sudo dnf install rust cargo gcc pkg-config gtk4-devel libadwaita-devel dnf5daemon-server
```

Clone and install locally to `~/.local` (release build with `--locked`, plus `.desktop` entry and icon):

```bash
git clone https://github.com/dev-Aatif/Veloce.git
cd Veloce
bash scripts/install-local.sh
```

Or run directly during development:

```bash
cargo test --locked
cargo run
```

---

## Documentation & Community

- [Architecture](ARCHITECTURE.md) — Threading model, `dnf5daemon` D-Bus integration, and search/queue design
- [Roadmap](ROADMAP.md) — Release channel strategy (`Fedora COPR`) and upcoming milestones
- [Contributing](CONTRIBUTING.md) — Bug reports, local checks, and PR guidelines
- [Security](SECURITY.md) — Vulnerability reporting policy

Licensed under [**GPL-3.0-or-later**](LICENSE).
