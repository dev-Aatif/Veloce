# Security Policy

## Reporting a Vulnerability

If you discover a security issue in Veloce (for example in the self-updater, Polkit/D-Bus handling, or COPR argument handling), **please do not open a public GitHub issue**.

Instead, report it privately via **GitHub Security Advisories** (`Security` → `Advisories` → `Report a vulnerability` on [dev-Aatif/Veloce](https://github.com/dev-Aatif/Veloce/security/advisories)).

## Privilege Model

- Veloce runs as an unprivileged user process and never invokes `sudo` directly.
- Package mutations (`Goal::do_transaction`, `Repo::enable_with_options`, `Repo::disable_with_options`) are authorized by Polkit through `dnf5daemon-server`.
- COPR enable/remove operations invoke `pkexec dnf5 copr <subcommand> -y -- <owner/project>` with strict slug validation.

## Release Verification

Prebuilt GitHub Release tarballs are signed with **minisign** and accompanied by `.sha256` checksums:

- **Minisign public key:** `RWSYiz16jlKKWpvOcp7k1XyQQlGIsL83wyrRbRApZ3eobe2jnZdAFiKo`

The self-updater (`src/updater.rs`) enforces HTTPS-only GitHub release URLs, verifies the SHA-256 checksum, and verifies the `.minisig` signature against the embedded public key before extracting or replacing the running binary.
