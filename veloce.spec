Name:           veloce
Version:        0.1.8
Release:        1%{?dist}
Summary:        Fast, GNOME-native DNF5 package manager for Fedora

License:        GPL-3.0-or-later
URL:            https://github.com/dev-Aatif/Veloce
Source0:        https://github.com/dev-Aatif/Veloce/archive/refs/tags/v%{version}/Veloce-%{version}.tar.gz
Source1:        %{name}-%{version}-vendor.tar.xz

BuildRequires:  appstream
BuildRequires:  cargo
BuildRequires:  desktop-file-utils
BuildRequires:  gcc
BuildRequires:  gtk4-devel >= 4.14
BuildRequires:  libadwaita-devel >= 1.5
BuildRequires:  pkgconf-pkg-config
BuildRequires:  rust

Requires:       dnf5daemon-server
Requires:       hicolor-icon-theme
Requires:       polkit
Recommends:     dnf5-plugins
Recommends:     libnotify

%description
Veloce is a lightweight GTK4 and Libadwaita front end for Fedora's
dnf5daemon-server, built for fast, transparent RPM package and DNF/COPR
repository management without store bloat or an always-resident daemon.

%prep
%autosetup -n Veloce-%{version} -a 1

mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
export CARGO_PROFILE_RELEASE_OPT_LEVEL=2
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
export CARGO_PROFILE_RELEASE_STRIP=false
cargo build --release --locked --offline

%install
install -Dpm 0755 target/release/veloce %{buildroot}%{_bindir}/veloce
install -Dpm 0644 data/io.github.veloce.App.desktop %{buildroot}%{_datadir}/applications/io.github.veloce.App.desktop
install -Dpm 0644 data/io.github.veloce.App.metainfo.xml %{buildroot}%{_datadir}/metainfo/io.github.veloce.App.metainfo.xml
install -Dpm 0644 data/icons/hicolor/scalable/apps/io.github.veloce.App.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.veloce.App.svg

%check
export CARGO_PROFILE_RELEASE_OPT_LEVEL=2
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
export CARGO_PROFILE_RELEASE_STRIP=false
cargo test --release --locked --offline
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.veloce.App.desktop
appstreamcli validate --no-net %{buildroot}%{_datadir}/metainfo/io.github.veloce.App.metainfo.xml

%files
%license LICENSE
%doc README.md ARCHITECTURE.md
%{_bindir}/veloce
%{_datadir}/applications/io.github.veloce.App.desktop
%{_datadir}/metainfo/io.github.veloce.App.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.veloce.App.svg

%changelog
* Mon Dec 28 2026 Veloce Contributors <Aatiff.P@proton.me> - 0.1.8-1
- Queue multiple repository GPG key import prompts sequentially instead of overwriting active dialogs
- Guard active transactions against unrelated errors and surface copyable error/warning details on transaction completion
- Fix download progress flashing backwards on new files and counting failed downloads as 100%
- Reset dead D-Bus connections on session recovery and preserve Repos scroll position on unrelated errors
- Lock queue popover mid-transaction, keep Queue Mode tooltip accurate, and roll back optimistic UI flags on saturated command sends
- Add cached summary and multi-word package search matching
- Restrict package Homepage link buttons to http/https URLs and avoid shadowing RPM icons in debug-only paths
- Show non-fatal DNF5 solver warnings in transaction previews and style removal-only confirmations as destructive

* Fri Dec 25 2026 Veloce Contributors <Aatiff.P@proton.me> - 0.1.7-1
- Default Updates tab to main packages only with a Main packages toggle and Preferences option
- Add keyboard-first package list navigation and bulk Queue Visible controls (Space/x, Shift+Up/Down, j/k, Ctrl+Shift+Q/A, Ctrl+Enter, Alt+1..4, Escape)
- Throttle DNF5 download progress updates (~12 Hz) with live download speed display
- Guard repository toggle switches while in flight to prevent overlapping D-Bus session resets

* Sat Dec 19 2026 Veloce Contributors <Aatiff.P@proton.me> - 0.1.6-1
- Move Queue Mode toggle from the header bar into the Updates toolbar
- Add a debounced filter bar, count summary, and Ctrl+F focus to the Updates tab
- Expand unit test coverage for package version formatting, byte deltas, and transaction summaries

* Sun Dec 13 2026 Veloce Contributors <Aatiff.P@proton.me> - 0.1.5-1
- Fix Replaced upgrade items labeled as red removals in transaction previews
- Preserve installed state and Remove button on updatable package detail pages
- Preserve ListView scroll position on queue actions via in-place row updates
- Remove silent 300-item Installed truncation and display live package counts

* Fri Dec 11 2026 Veloce Contributors <Aatiff.P@proton.me> - 0.1.4-1
- Initial Fedora RPM package with offline vendored crates and self-update disabled
