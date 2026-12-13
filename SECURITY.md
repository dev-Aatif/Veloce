# Security Policy

## Reporting a Vulnerability

If you discover a security issue in Veloce (for example in Polkit/D-Bus handling, file/path handling, or COPR argument handling), **please do not open a public GitHub issue**.

Instead, report it privately via **GitHub Security Advisories** (`Security` → `Advisories` → `Report a vulnerability` on [dev-Aatif/Veloce](https://github.com/dev-Aatif/Veloce/security/advisories)).

## Privilege Model

- Veloce runs as an unprivileged user process and never invokes `sudo` directly.
- Package mutations (`Goal::do_transaction`, `Repo::enable_with_options`, `Repo::disable_with_options`) are authorized by Polkit through `dnf5daemon-server`.
- COPR enable/remove operations invoke `pkexec dnf5 copr <subcommand> -y -- <owner/project>` with strict slug validation.

## Package Distribution & Verification

Official binary packages are distributed strictly via **Fedora COPR** ([gumzilla/veloce](https://copr.fedorainfracloud.org/coprs/gumzilla/veloce/)), built in isolated mock chroots with vendored crates (`--locked --offline`), signed with the COPR repository GPG key, and verified automatically by `dnf5`.

*(Prebuilt GitHub Release tarballs from `v0.1.0`–`v0.1.4` and the built-in self-updater have been deprecated and removed.)*
