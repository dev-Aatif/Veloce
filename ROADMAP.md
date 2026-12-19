# Veloce Roadmap & Distribution Strategy

This document tracks Veloce's release-channel strategy and upcoming engineering milestones.

---

## 1. Project Scope & Guiding Principles

Veloce is a **GNOME-native, RPM-only** package manager built with Rust, GTK4, Libadwaita, and `zbus` on top of Fedora's `dnf5daemon-server` (`org.rpm.dnf.v0`).

- **Pairs cleanly with Flatpak tools:** Veloce focuses strictly on RPM packages and DNF repositories, leaving Flatpaks to **Bazaar** and **Warehouse**.
- **Low-noise by default:** User-installed RPMs and primary applications are surfaced first; library dependencies and `-devel` / `-doc` subpackages remain one toggle away.
- **No always-resident store daemon:** `dnf5daemon-server` activates on demand via D-Bus, and optional update notifications use a lightweight `systemd --user` timer (`data/systemd/veloce-update-check.timer`).

---

## 2. Release Channel Strategy

| Channel | Status | Target Milestone | Verdict |
| :--- | :--- | :--- | :--- |
| **Fedora COPR** (native `.rpm`) | **Live (`gumzilla/veloce`)** | `v0.1.4+` | **Sole binary release channel** for Fedora users—no Rust toolchain or GTK4 devel headers needed, and updates are signed and managed natively by `dnf5`. |
| **GitHub Releases** (`.tar.gz` + `install.sh`) | **Deprecated** | `v0.1.0–v0.1.4` | **Retired** in favor of Fedora COPR to avoid maintaining duplicate tarball builds, signing keys, and an in-app self-updater. |
| **`crates.io`** (`cargo install veloce`) | Optional / Low priority | `v0.2.x+` | Requires `rust`, `cargo`, `gcc`, `gtk4-devel`, and `libadwaita-devel` on the user's machine and cannot install `.desktop`, icon, or systemd unit files cleanly. |
| **Flatpak / Flathub** | **Not planned** | — | Flatpak's sandbox conflicts directly with host `org.rpm.dnf.v0` (`dnf5daemon-server`) access and `pkexec dnf5 copr`. |

### Packaging Note for COPR

GitHub Release tarball automation (`.github/workflows/release.yml`, `scripts/package-release.sh`) and the built-in self-updater (`src/updater.rs`) have been retired so `dnf5` owns all binary installs and upgrades cleanly via [gumzilla/veloce](https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/).

---

## 3. Milestones

### `v0.1.0` — Initial Public Release *(Current)*

- **Core views:** `Search`, `Updates`, `Installed`, and `Repos` tabs with virtualized `GtkListView` lists and push `AdwNavigationPage` details (`DetailPageHandle`).
- **DNF5 D-Bus integration (`src/dbus/mod.rs`, `src/backend.rs`):** `list_fd` JSON streaming, automatic session recovery, GPG key confirmation prompts, and `pkexec dnf5 copr` management.
- **Hybrid workflow:** Immediate 1-click actions with dependency/disk-delta `TransactionPreview` confirmation, plus toggleable **Queue Mode** (`PendingQueue`).
- **Live feedback & cancellation:** Real-time download byte/percentage progress, `BusyStatus` header indicators, and non-blocking `Goal::cancel` support.
- **Branding & preferences:** Embedded vector icon (`data/icons/hicolor/scalable/apps/io.github.veloce.App.svg`), `.desktop` launcher, `PreferencesDialog`, `AboutDialog`, and `AppSettings` (`~/.config/veloce/settings.json`) (the initial GitHub Releases tarball & self-updater flow was later retired in favor of COPR).

### `v0.1.x` — Real-World Stabilization *(Next 1–2 Weeks)*

Focus on validating Veloce as a daily driver on COPR:

- **Live `Goal::cancel` edge cases:** Verify cancellation behavior across both the DNF download phase and the post-download RPM scriptlet/install boundary on Fedora.
- ~~Deprecate GitHub Releases & retire self-updater~~ — done: retired `.github/workflows/release.yml`, `scripts/package-release.sh`, and `src/updater.rs` so Fedora COPR is the sole binary release channel and `dnf5` owns all upgrades.
- **Responsive layout & error copy polish:** Improve narrow-window header/action-bar wrapping and translate raw D-Bus/Polkit error strings into clearer user-facing messages.
- ~~Move Queue toggle into the Updates toolbar~~ — done: relocated `queue_toggle` from the main header bar into `updates_toolbar` on the **Updates** tab, keeping the header bar cleaner.
- ~~Updates filter/search bar~~ — done: added a debounced `GtkSearchEntry` filter bar and count summary to the **Updates** tab (with `Ctrl+F` focus support) to filter available updates by package name or summary.
- ~~Queue-action scroll preservation~~ — done: `PackageRowObject::update_presentation` and `sync_store_presentation` update rows in place without re-splicing `ListStore`s, preserving `GtkListView` scroll position on queue/unqueue actions.
- ~~Expanded unit test coverage (`src/model.rs`)~~ — done: added unit tests for `Package::display_version`, `format_bytes` / `format_signed_bytes`, `contains_ascii_icase`, and `TransactionPreview` action breakdown for `Downgrade` and `Reinstall`.

### `v0.2.0` — Fedora COPR & Essential RPM Workflows

Target release for broad Fedora adoption:

- ~~**Fedora COPR packaging:**~~ — shipped (`gumzilla/veloce`):
  - ~~Add `veloce.spec` and AppStream metadata (`data/io.github.veloce.App.metainfo.xml`)~~ — ready: `veloce.spec`, `.copr/Makefile` (vendored SRPM builder), `LICENSE`, AppStream metainfo, and CI dry-run are in place.
  - ~~Enable the Fedora COPR project and GitHub tag webhook for automated RPM builds on `v*` releases.~~ — live on [gumzilla/veloce](https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/) for Fedora 43, 44, and 45 (`x86_64` and `aarch64`).
- **Transaction History view:**
  - Surface past DNF5 transactions (installs, upgrades, removals, timestamps, rollback/details context) using `org.rpm.dnf.v0.History`.
  - Include **failed transactions** alongside successful ones, with the full error text easy to copy for sharing or terminal troubleshooting (supplementing DNF5 history with locally captured resolve/transaction error details where DNF5 does not persist them).
- **Local `.rpm` file support:**
  - Accept local `.rpm` paths via CLI argument and `MimeType=application/x-rpm;` in `data/io.github.veloce.App.desktop`, resolving dependencies through `Rpm::install` + `TransactionPreview`.
- **Non-blocking background refreshes:**
  - Decouple slow background tasks (`LoadInstalled`, `RefreshMetadata`) from interactive `Search` and `FetchPackageDetails` queries so browsing never waits behind a full installed-package dump.

### `v0.3.0` — Power-User Polish

- **Downgrade & Reinstall actions:** Expose `Rpm::downgrade` and `Rpm::reinstall` (already defined in `src/dbus/mod.rs`) in `DetailPageHandle` alongside `TransactionPreview` support.
- **Related & dependency package selection:** When inspecting or selecting a package or dependency, allow users to pick companion/related packages (such as sibling subpackages, optional plugins/docs, or related dependencies) in the same selection/queue action without manually searching each one.
- **Security & CVE advisory badges:** Query `org.rpm.dnf.v0.Advisory` to highlight security updates and bugfix advisories directly in the **Updates** tab and detail page.
- ~~In-app systemd timer toggle~~ — shipped: Preferences → Update Notifications (daily / weekly / monthly).
- **Repos scroll/focus preservation:** Keep list scroll position and keyboard focus stable when toggling repositories in the **Repos** tab.

---

## 4. Explicit Non-Goals

To keep Veloce fast, focused, and maintainable, the following are intentionally out of scope:

- **Flatpak / Snap management:** Better handled by dedicated GNOME apps such as **Bazaar** and **Warehouse**.
- **App-store social bloat:** No user reviews, star ratings, curated editorial banners, or screenshot carousels.
- **Always-resident background daemon:** Veloce should never consume memory when closed; D-Bus activation and an optional `systemd --user` timer cover background needs.
- **Synaptic-style multi-pane flag tables:** Keep power-user DNF capability behind clean Libadwaita ergonomics rather than dense legacy UI tables.
