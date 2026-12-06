# Contributing to Veloce

Contributions, bug reports, and UX feedback are very welcome! Veloce is an early-beta GNOME-native RPM manager for Fedora, and real-world testing helps shape it toward `v0.2.0` (COPR packaging, Transaction History, and local `.rpm` support).

## Project Scope

Before proposing large new features, please review [ROADMAP.md](ROADMAP.md) and [ARCHITECTURE.md](ARCHITECTURE.md). In short:
- **In scope:** RPM packages, DNF5 repositories, COPR management, Libadwaita ergonomics, accessibility, and fast D-Bus/pipe integration with `dnf5daemon-server`.
- **Out of scope:** Flatpak/Snap support, user reviews/star ratings, or an always-resident background daemon.

## Local Development

Install build dependencies on Fedora 43+:

```bash
sudo dnf install rust cargo clippy gcc pkg-config gtk4-devel libadwaita-devel dnf5daemon-server
```

Run tests, linter, and the app:

```bash
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
RUST_LOG=veloce=debug cargo run
```

## Pull Request Checklist

1. Keep changes focused and consistent with existing GTK4/Libadwaita and Tokio backend separation.
2. Add or update unit tests in `src/model.rs`, `src/updater.rs`, `src/notifier.rs`, or `src/backend.rs` for new logic or bug fixes.
3. Ensure `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` pass cleanly.
4. For UI changes, check narrow-window behavior (`360px` width) and keyboard/accessible labels.

## Reporting Bugs

Please use the [Bug Report template](https://github.com/dev-Aatif/Veloce/issues/new?template=bug_report.yml) and include your Fedora release, install method, and `RUST_LOG=veloce=debug` output when available.
