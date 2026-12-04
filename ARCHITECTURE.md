# Veloce Architecture

## 1. High-Level Architecture

Veloce separates UI rendering (GTK4/Libadwaita main thread) from D-Bus / DNF5 operations (dedicated Tokio runtime thread), connected via bounded `async_channel` queues:

```
┌──────────────────────────────────┐       AppCommand       ┌────────────────────────────────────┐
│  GTK4 / Libadwaita Main Thread   │ ─────────────────────▶ │  Tokio Backend Worker              │
│  (VeloceWindow, Views, Dialogs)  │                        │  (dnf5daemon Session + zbus)       │
│                                  │ ◀───────────────────── │                                    │
│  glib::spawn_future_local        │        AppEvent        │  - list_fd pipe JSON streaming     │
└──────────────────────────────────┘                        │  - Goal resolve/do_transaction     │
                                                            │  - D-Bus progress signal listener  │
                                                            │  - pkexec dnf5 copr helper         │
                                                            └──────────────────┬─────────────────┘
                                                                               │ D-Bus (System Bus)
                                                                               ▼
                                                            ┌────────────────────────────────────┐
                                                            │  dnf5daemon-server                 │
                                                            │  /org/rpm/dnf/v0 + Polkit          │
                                                            └────────────────────────────────────┘
```

## 2. Why `dnf5daemon` + `list_fd`?

1. **No C++ FFI:** `zbus` communicates with `org.rpm.dnf.v0` directly over the System Bus.
2. **Built-in Polkit privilege separation:** Unprivileged searches and metadata queries run with zero prompts; mutations (`Goal::do_transaction`, `Repo::enable_with_options`, `Repo::disable_with_options`) trigger Polkit only when needed.
3. **No D-Bus message size limits:** `org.rpm.dnf.v0.rpm.Rpm.list()` warns about hitting D-Bus reply size limits on large queries. Veloce uses `list_fd(options, pipe_write_fd)` and reads newline-delimited JSON objects from the read end of the pipe asynchronously on Tokio.
4. **Resilient sessions:** `SessionManager::open_session` can expire or fail if `dnf5daemon-server` restarts. The backend worker wraps calls in automatic session recovery (`ensure_session` / retry on `UnknownObject`).

## 3. Noise Reduction & Ranking Rules

- **Installed view:** Filters to `reason == "user"` by default (`InstalledFilter::UserInstalled`), hiding auto-installed libraries (`reason == "dependency"`, `"weak"`, `"group"`). A switch lets the user inspect all installed RPMs.
- **Search view:** Queries `rpm.Rpm.list_fd` and scores results (`rank_package_match`):
  1. Exact name match > prefix match > substring in name > summary/description match.
  2. Penalties for `-devel`, `-debuginfo`, `-debugsource`, `-doc`, `-static`, and language-ecosystem subpackages (`lib*`, `python3-*`, `perl-*`, `ghc-*`, `rubygem-*`) unless explicitly searched or **All RPMs** is enabled.

## 4. Hybrid Transaction Model

- **Immediate mode (default):** Clicking **Install**, **Remove**, or **Upgrade** calls `Rpm::{install,remove,upgrade}` -> `Goal::resolve` -> opens a confirmation `AdwAlertDialog` showing every package that will be installed, upgraded, or removed plus net disk delta. Confirming calls `Goal::do_transaction`. Canceling calls `Goal::reset`.
- **Queue mode (toggleable):** Clicking actions adds/removes entries in `PendingQueue`. A bottom banner shows `"N changes queued — Review & Apply"`. Clicking Apply resolves the entire batch together via `Goal::resolve` and shows the same preview dialog before executing.

## 5. Repo & COPR Management

- **Existing repos:** Listed via `org.rpm.dnf.v0.rpm.Repo.list` and toggled via `Repo::enable_with_options` / `Repo::disable_with_options`.
- **COPR add/remove:** `dnf5daemon` does not expose a dedicated COPR plugin interface, so Veloce delegates `copr enable <user/repo> -y` and `copr remove <user/repo> -y` to `pkexec dnf5 copr ...` and then calls `Base::reset` / reopens the session so new repos appear immediately.
