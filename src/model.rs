use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// How often the optional background job checks for RPM updates and sends a notification.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NotifyInterval {
    #[default]
    Off,
    Daily,
    Weekly,
    Monthly,
}

impl NotifyInterval {
    pub const ALL: [NotifyInterval; 4] = [Self::Off, Self::Daily, Self::Weekly, Self::Monthly];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Daily => "Once a day",
            Self::Weekly => "Once a week",
            Self::Monthly => "Once a month",
        }
    }

    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|i| *i == self).unwrap_or(0) as u32
    }

    pub fn from_index(index: u32) -> Self {
        Self::ALL.get(index as usize).copied().unwrap_or_default()
    }
}

/// User preferences persisted to `${XDG_CONFIG_HOME:-~/.config}/veloce/settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    pub user_installed_only: bool,
    pub updates_main_only: bool,
    pub include_low_level_search: bool,
    pub queue_mode: bool,
    pub default_allow_erasing: bool,
    /// Background update-notification schedule (managed through a systemd user timer).
    pub update_notify_interval: NotifyInterval,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            user_installed_only: true,
            updates_main_only: true,
            include_low_level_search: false,
            queue_mode: false,
            default_allow_erasing: false,
            update_notify_interval: NotifyInterval::Off,
        }
    }
}

impl AppSettings {
    pub fn config_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("veloce").join("settings.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&path, json.as_bytes());
        }
    }
}

/// Writes `contents` to a sibling temp file and renames it over `path`, so a crash mid-write
/// can never leave a truncated settings file behind.
fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp_path = path.with_file_name(tmp_name);
    std::fs::write(&tmp_path, contents)?;
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn de_string_or_default<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    struct StringOrScalarVisitor;

    impl<'de> Visitor<'de> for StringOrScalarVisitor {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string, integer, boolean, or null")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }

        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
            Ok(v.to_string())
        }
    }

    deserializer.deserialize_any(StringOrScalarVisitor)
}

fn de_u64_or_default<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    struct U64OrNullVisitor;

    impl<'de> Visitor<'de> for U64OrNullVisitor {
        type Value = u64;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a non-negative integer or null")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(0)
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(0)
        }

        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v.max(0) as u64)
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(v.trim().parse::<u64>().unwrap_or(0))
        }
    }

    deserializer.deserialize_any(U64OrNullVisitor)
}

fn de_bool_or_default<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    struct BoolOrNullVisitor;

    impl<'de> Visitor<'de> for BoolOrNullVisitor {
        type Value = bool;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a boolean or null")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(false)
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(false)
        }

        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
            Ok(v)
        }

        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(v != 0)
        }

        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(v != 0)
        }
    }

    deserializer.deserialize_any(BoolOrNullVisitor)
}

fn de_vec_string_or_default<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct VecStringOrNullVisitor;

    impl<'de> Visitor<'de> for VecStringOrNullVisitor {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string array or null")
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(elem) = seq.next_element::<Option<String>>()? {
                if let Some(s) = elem {
                    items.push(s);
                }
            }
            Ok(items)
        }
    }

    deserializer.deserialize_any(VecStringOrNullVisitor)
}

/// Core package representation parsed from `dnf5daemon` (`list` or `list_fd` JSON stream).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub epoch: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub version: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub release: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub arch: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub evr: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub nevra: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub full_nevra: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub repo_id: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub from_repo_id: String,
    #[serde(default, deserialize_with = "de_bool_or_default")]
    pub is_installed: bool,
    #[serde(default, deserialize_with = "de_u64_or_default")]
    pub install_size: u64,
    #[serde(default, deserialize_with = "de_u64_or_default")]
    pub download_size: u64,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub summary: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub description: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub url: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub license: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub reason: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub vendor: String,
    #[serde(default, deserialize_with = "de_string_or_default")]
    pub group: String,
    #[serde(default, deserialize_with = "de_vec_string_or_default")]
    pub requires: Vec<String>,
    #[serde(default, deserialize_with = "de_vec_string_or_default")]
    pub provides: Vec<String>,
    #[serde(default, deserialize_with = "de_vec_string_or_default")]
    pub files: Vec<String>,
}

impl Package {
    /// Returns the human-friendly repository badge label (e.g., `copr:timlau:yumex-ng` -> `COPR · timlau/yumex-ng`).
    pub fn repo_badge(&self) -> String {
        let raw = if self.is_installed && !self.from_repo_id.is_empty() {
            &self.from_repo_id
        } else if !self.repo_id.is_empty() {
            &self.repo_id
        } else {
            return "unknown".to_string();
        };

        if let Some(slug) = copr_slug_from_repo_id(raw) {
            return format!("COPR · {slug}");
        }
        raw.to_string()
    }

    /// Best display version string (`version-release` or `evr`).
    pub fn display_version(&self) -> String {
        if !self.version.is_empty() && !self.release.is_empty() {
            format!("{}-{}", self.version, self.release)
        } else if !self.evr.is_empty() {
            self.evr.clone()
        } else {
            String::new()
        }
    }

    /// True if this package was explicitly installed by the user (`reason == "user"`).
    pub fn is_user_installed(&self) -> bool {
        self.is_installed && self.reason.eq_ignore_ascii_case("user")
    }

    /// True if this installed package is a primary/top-level package (explicitly installed by the
    /// user, via an external RPM, or as a Fedora comps group member) rather than an auto-pulled
    /// dependency or weak dependency.
    pub fn is_primary_installed(&self) -> bool {
        self.is_installed
            && matches!(
                self.reason.to_ascii_lowercase().as_str(),
                "user" | "group" | "external-user" | "external user"
            )
    }
}

/// Formats an architecture-qualified DNF5 package specification when `arch` is present.
pub fn package_spec(name: &str, arch: &str) -> String {
    if arch.is_empty() {
        name.to_string()
    } else {
        format!("{name}.{arch}")
    }
}

/// Extracts `owner/project` from a Fedora COPR repo ID (with or without leading `@`).
pub fn copr_slug_from_repo_id(repo_id: &str) -> Option<String> {
    let normalized = repo_id.strip_prefix('@').unwrap_or(repo_id);
    let rest = normalized.strip_prefix("copr:copr.fedorainfracloud.org:")?;
    let mut parts = rest.split(':');
    let owner = parts.next()?;
    let project = parts.next()?;
    if owner.is_empty() || project.is_empty() {
        return None;
    }
    Some(format!("{owner}/{project}"))
}

/// Validates a COPR `owner/project` slug (supporting `@group/project`), rejecting leading dashes.
pub fn is_valid_copr_slug(slug: &str) -> bool {
    let mut parts = slug.split('/');
    let Some(owner) = parts.next() else {
        return false;
    };
    let Some(project) = parts.next() else {
        return false;
    };
    if parts.next().is_some() || owner.is_empty() || project.is_empty() {
        return false;
    }
    let valid_part = |s: &str| {
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        first.is_ascii_alphanumeric()
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let owner_body = owner.strip_prefix('@').unwrap_or(owner);
    !owner_body.is_empty() && valid_part(owner_body) && valid_part(project)
}

/// Case-insensitive ASCII substring search without allocating a lowercased copy.
pub fn contains_ascii_icase(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Repository metadata from `org.rpm.dnf.v0.rpm.Repo.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub is_copr: bool,
}

impl RepoInfo {
    pub fn from_id(id: String, name: String, enabled: bool) -> Self {
        let is_copr = id.starts_with("copr:");
        Self {
            id,
            name,
            enabled,
            is_copr,
        }
    }
}

/// Action kind for immediate or queued package operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueAction {
    Install,
    Remove,
    Upgrade,
}

impl QueueAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Install => "Install",
            Self::Remove => "Remove",
            Self::Upgrade => "Upgrade",
        }
    }
}

/// Staged transaction queue keyed by `(package_name, arch)` so multi-arch packages remain distinct
/// and conflicting actions on the same package replace each other cleanly.
#[derive(Debug, Default, Clone)]
pub struct PendingQueue {
    items: BTreeMap<(String, String), QueueAction>,
}

impl PendingQueue {
    pub fn toggle(&mut self, pkg_name: &str, arch: &str, action: QueueAction) -> bool {
        let key = (pkg_name.to_string(), arch.to_string());
        if self.items.get(&key) == Some(&action) {
            self.items.remove(&key);
            false
        } else {
            self.items.insert(key, action);
            true
        }
    }

    /// Queues all items not yet queued with their target action, or unqueues all of them if every
    /// item is already queued with that action. Returns `(added, changed_count)`.
    pub fn toggle_batch(&mut self, items: &[(String, String, QueueAction)]) -> (bool, usize) {
        if items.is_empty() {
            return (false, 0);
        }
        let all_queued = items
            .iter()
            .all(|(name, arch, action)| self.get(name, arch) == Some(*action));
        let mut changed = 0usize;
        if all_queued {
            for (name, arch, _) in items {
                if self.remove(name, arch) {
                    changed += 1;
                }
            }
            (false, changed)
        } else {
            for (name, arch, action) in items {
                if self.get(name, arch) != Some(*action) {
                    self.items.insert((name.clone(), arch.clone()), *action);
                    changed += 1;
                }
            }
            (true, changed)
        }
    }

    pub fn remove(&mut self, pkg_name: &str, arch: &str) -> bool {
        self.items
            .remove(&(pkg_name.to_string(), arch.to_string()))
            .is_some()
    }

    pub fn get(&self, pkg_name: &str, arch: &str) -> Option<QueueAction> {
        if self.items.is_empty() {
            return None;
        }
        self.items
            .get(&(pkg_name.to_string(), arch.to_string()))
            .copied()
    }

    pub fn entries(&self) -> Vec<(String, String, QueueAction)> {
        self.items
            .iter()
            .map(|((name, arch), action)| (name.clone(), arch.clone(), *action))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn partition(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let mut install = Vec::new();
        let mut remove = Vec::new();
        let mut upgrade = Vec::new();
        for ((name, arch), action) in &self.items {
            let spec = package_spec(name, arch);
            match action {
                QueueAction::Install => install.push(spec),
                QueueAction::Remove => remove.push(spec),
                QueueAction::Upgrade => upgrade.push(spec),
            }
        }
        (install, remove, upgrade)
    }
}

/// Single resolved item returned by `Goal::resolve` for the confirmation preview dialog.
#[derive(Debug, Clone)]
pub struct TransactionItemPreview {
    pub name: String,
    pub evr: String,
    pub arch: String,
    pub repo_id: String,
    pub action: String,
    pub reason: String,
    pub install_size: u64,
    pub download_size: u64,
}

/// Full transaction preview returned before `Goal::do_transaction` is invoked.
#[derive(Debug, Clone)]
pub struct TransactionPreview {
    pub items: Vec<TransactionItemPreview>,
    pub problems: Vec<String>,
    pub has_errors: bool,
    pub allow_erasing: bool,
    pub total_download_bytes: u64,
    pub net_install_delta_bytes: i64,
}

impl TransactionPreview {
    pub fn from_items(
        items: Vec<TransactionItemPreview>,
        problems: Vec<String>,
        resolve_code: u32,
        allow_erasing: bool,
    ) -> Self {
        let mut total_download_bytes: u64 = 0;
        let mut net_install_delta_bytes: i64 = 0;

        for item in &items {
            match item.action.as_str() {
                "Install" | "Upgrade" | "Downgrade" | "Reinstall" => {
                    total_download_bytes = total_download_bytes.saturating_add(item.download_size);
                    net_install_delta_bytes += item.install_size as i64;
                }
                "Remove" | "Replaced" => {
                    net_install_delta_bytes -= item.install_size as i64;
                }
                _ => {}
            }
        }

        Self {
            items,
            problems,
            has_errors: resolve_code >= 2,
            allow_erasing,
            total_download_bytes,
            net_install_delta_bytes,
        }
    }

    /// Short per-action breakdown such as `2 to install · 1 to upgrade · 1 to remove`.
    pub fn action_summary(&self) -> String {
        let count = |actions: &[&str]| {
            self.items
                .iter()
                .filter(|i| actions.contains(&i.action.as_str()))
                .count()
        };
        let parts = [
            (count(&["Install"]), "to install"),
            (count(&["Upgrade"]), "to upgrade"),
            (count(&["Downgrade"]), "to downgrade"),
            (count(&["Reinstall"]), "to reinstall"),
            (count(&["Remove"]), "to remove"),
            (count(&["Replaced"]), "replaced"),
        ];
        parts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, label)| format!("{n} {label}"))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Commands sent from the GTK4 UI thread to the Tokio backend worker.
#[derive(Debug, Clone)]
pub enum AppCommand {
    Reconnect,
    Search {
        query: String,
        include_low_level: bool,
    },
    FetchPackageDetails {
        name: String,
        arch: String,
        updates_only: bool,
        prefer_installed: bool,
    },
    LoadUpdates,
    LoadInstalled,
    LoadRepos,
    ToggleRepo {
        repo_id: String,
        enable: bool,
    },
    AddCopr {
        slug: String,
    },
    RemoveCopr {
        slug: String,
    },
    PrepareTransaction {
        install: Vec<String>,
        remove: Vec<String>,
        upgrade: Vec<String>,
        allow_erasing: bool,
    },
    ExecutePreparedTransaction,
    CancelTransaction,
    ConfirmRepoKey {
        key_id: String,
        confirmed: bool,
    },
    ResetGoal,
    RefreshMetadata,
}

/// Events emitted from the Tokio backend worker to the GTK4 UI thread.
#[derive(Debug, Clone)]
pub enum AppEvent {
    BackendReady,
    BackendDisconnected(String),
    Busy(bool),
    BusyStatus(Option<String>),
    SearchResults {
        query: String,
        packages: Vec<Package>,
    },
    PackageDetails(Box<Package>),
    PackageDetailsNotFound {
        name: String,
        arch: String,
    },
    UpdatesLoaded(Vec<Package>),
    InstalledLoaded(Vec<Package>),
    ReposLoaded(Vec<RepoInfo>),
    CoprAdded(String),
    TransactionPrepared(TransactionPreview),
    TransactionPhaseUncancellable,
    TransactionProgress {
        fraction: f64,
        status: String,
    },
    KeyImportRequest {
        key_id: String,
        user_ids: Vec<String>,
        fingerprint: String,
        url: String,
    },
    TransactionFinished {
        rpm_applied: bool,
        message: String,
        error_details: Option<String>,
    },
    Toast(String),
    Error(String),
}

/// Returns `true` for low-level RPMs (-devel, -debuginfo, libraries, language bindings) that clutter
/// default search unless the user enables "All RPMs" or searches specifically for them.
pub fn is_low_level_rpm(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const SUFFIXES: &[&str] = &[
        "-devel",
        "-static",
        "-debuginfo",
        "-debugsource",
        "-doc",
        "-docs",
        "-libs",
        "-common",
        "-data",
        "-gir",
        "-vala",
    ];
    if SUFFIXES.iter().any(|s| lower.ends_with(s)) {
        return true;
    }

    // Well-known desktop/system packages starting with `lib` that are not libraries.
    if lower.starts_with("lib")
        && !lower.starts_with("libre")
        && !lower.starts_with("libvirt")
        && !lower.starts_with("liberation")
    {
        return true;
    }

    const PREFIXES: &[&str] = &[
        "python3-",
        "perl-",
        "rubygem-",
        "ghc-",
        "golang-",
        "rust-",
        "texlive-",
        "nodejs-",
        "mingw32-",
        "mingw64-",
    ];
    PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// Returns `true` when the user's query explicitly asks for technical/library RPMs.
pub fn is_explicit_technical_query(query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    q.contains("-devel")
        || q.contains("-static")
        || q.contains("-debug")
        || q.contains("-doc")
        || q.contains("-libs")
        || q.contains("-common")
        || q.contains("-data")
        || q.contains("-gir")
        || q.contains("-vala")
        || q.starts_with("lib")
        || q.starts_with("python3-")
        || q.starts_with("perl-")
        || q.starts_with("rubygem-")
        || q.starts_with("ghc-")
        || q.starts_with("golang-")
        || q.starts_with("rust-")
        || q.starts_with("texlive-")
        || q.starts_with("nodejs-")
        || q.starts_with("mingw32-")
        || q.starts_with("mingw64-")
        || q.contains("::")
}

/// Maximum number of packages returned for a single search query.
pub const SEARCH_RESULT_LIMIT: usize = 150;

/// Determines whether a package should remain visible in search results.
pub fn should_include_in_search(pkg: &Package, query: &str, include_low_level: bool) -> bool {
    if include_low_level || !is_low_level_rpm(&pkg.name) {
        return true;
    }
    let trimmed = query.trim();
    pkg.name.eq_ignore_ascii_case(trimmed) || is_explicit_technical_query(trimmed)
}

/// Returns `true` only for well-formed `http://` or `https://` URLs with no whitespace or control characters.
pub fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || c.is_ascii_control())
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("http://") && trimmed.len() > 7)
        || (lower.starts_with("https://") && trimmed.len() > 8)
}

/// Splits a search query into non-empty lowercase tokens.
pub fn search_tokens(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect()
}

/// Returns `true` when every token in `query` appears in either `pkg.name` or `pkg.summary`.
pub fn matches_search_query(pkg: &Package, query: &str) -> bool {
    let tokens = search_tokens(query);
    if tokens.is_empty() {
        return false;
    }
    tokens
        .iter()
        .all(|t| contains_ascii_icase(&pkg.name, t) || contains_ascii_icase(&pkg.summary, t))
}

/// Ranks a package against a search query so real applications/CLI tools appear before libraries.
/// Lower score = higher priority in results.
pub fn search_rank(pkg: &Package, query: &str) -> (u8, u8, String) {
    let q = query.trim().to_ascii_lowercase();
    let tokens = search_tokens(&q);
    let name = pkg.name.to_ascii_lowercase();

    let match_tier = if name == q {
        0
    } else if name.starts_with(&q) {
        1
    } else if name.contains(&q)
        || (tokens.len() > 1 && tokens.iter().all(|t| name.contains(t.as_str())))
    {
        2
    } else if contains_ascii_icase(&pkg.summary, &q) {
        3
    } else if tokens.len() > 1
        && tokens
            .iter()
            .all(|t| name.contains(t.as_str()) || contains_ascii_icase(&pkg.summary, t))
    {
        4
    } else {
        5
    };

    // Only penalize low-level RPMs if the user didn't explicitly ask for a technical prefix/suffix.
    let noise_tier = if !is_explicit_technical_query(&q) && is_low_level_rpm(&pkg.name) {
        1
    } else {
        0
    };

    (noise_tier, match_tier, name)
}

/// Formats bytes into a concise human-readable string (e.g., `14.2 MB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_signed_bytes(delta: i64) -> String {
    if delta >= 0 {
        format!("+{}", format_bytes(delta as u64))
    } else {
        format!("-{}", format_bytes(delta.unsigned_abs()))
    }
}

/// Returns `"1 change"` / `"3 changes"` style text for a count.
pub fn pluralize(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// Truncates `text` to at most `max_chars` characters, appending an ellipsis when cut.
pub fn truncate_with_ellipsis(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push('…');
    out
}

/// Groups a hex fingerprint into blocks of four characters for easier visual comparison.
pub fn format_fingerprint(raw: &str) -> String {
    let compact: Vec<char> = raw.chars().filter(|c| !c.is_whitespace()).collect();
    compact
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// User-facing error text: a short plain-language summary plus the raw technical details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserError {
    pub summary: String,
    pub details: String,
}

/// Translates raw D-Bus / Polkit / DNF / curl error chains into short, readable sentences.
/// The original text is always preserved in `details` so it can be inspected and copied.
pub fn humanize_error(raw: &str) -> UserError {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let summary = if lower.contains("authentication cancelled") {
        "Authentication was cancelled."
    } else if lower.contains("accessdenied")
        || lower.contains("not authorized")
        || lower.contains("polkit")
        || lower.contains("policykit")
    {
        "Authorization was denied. Administrator permission is required for this action."
    } else if lower.contains("serviceunknown")
        || lower.contains("namehasnoowner")
        || lower.contains("unknownobject")
    {
        "The DNF5 daemon is not reachable. Try reconnecting."
    } else if lower.contains("could not resolve host")
        || lower.contains("cannot download")
        || lower.contains("failed to download")
        || lower.contains("curl error")
        || lower.contains("network is unreachable")
    {
        "Could not reach the repository. Check your network connection and try again."
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "The operation timed out. Please try again."
    } else if lower.contains("no match for argument") || lower.contains("no matching packages") {
        "No matching package was found in the enabled repositories."
    } else if lower.contains("gpg") && lower.contains("fail") {
        "A package or repository signature could not be verified."
    } else {
        return UserError {
            summary: truncate_with_ellipsis(trimmed, 160),
            details: trimmed.to_string(),
        };
    };
    UserError {
        summary: summary.to_string(),
        details: trimmed.to_string(),
    }
}

/// A ready-to-run terminal command shown on the package detail page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyCommand {
    pub label: &'static str,
    pub command: String,
    pub needs_root: bool,
}

/// Quotes a shell argument only when it contains characters outside the safe set.
pub fn shell_quote(arg: &str) -> String {
    let safe = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '@' | '%' | ':' | ',' | '/' | '='));
    if safe {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Builds the terminal commands relevant to `pkg`'s current state for the detail page.
/// Returns an empty list for names that could be mistaken for command-line options.
pub fn package_copy_commands(pkg: &Package) -> Vec<CopyCommand> {
    if pkg.name.is_empty() || pkg.name.starts_with('-') {
        return Vec::new();
    }
    let spec = shell_quote(&package_spec(&pkg.name, &pkg.arch));
    let name = shell_quote(&pkg.name);
    let cmd = |label: &'static str, command: String, needs_root: bool| CopyCommand {
        label,
        command,
        needs_root,
    };

    let mut out = vec![
        cmd("Show package info", format!("dnf5 info {spec}"), false),
        cmd("Check for updates", format!("dnf5 check-update {name}"), false),
        cmd("List dependencies", format!("dnf5 repoquery --requires {spec}"), false),
    ];
    if pkg.is_installed {
        out.push(cmd("List installed files", format!("rpm -ql {name}"), false));
        out.push(cmd(
            "List packages that depend on it",
            format!("dnf5 repoquery --installed --whatrequires {name}"),
            false,
        ));
        out.push(cmd("Upgrade", format!("sudo dnf5 upgrade {spec}"), true));
        out.push(cmd("Reinstall", format!("sudo dnf5 reinstall {spec}"), true));
        out.push(cmd("Remove", format!("sudo dnf5 remove {spec}"), true));
    } else {
        out.push(cmd("Install", format!("sudo dnf5 install {spec}"), true));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pkg(name: &str, summary: &str) -> Package {
        Package {
            name: name.to_string(),
            epoch: "0".into(),
            version: "1.0.0".into(),
            release: "1.fc42".into(),
            arch: "x86_64".into(),
            evr: "1.0.0-1.fc42".into(),
            nevra: format!("{name}-1.0.0-1.fc42.x86_64"),
            full_nevra: format!("{name}-0:1.0.0-1.fc42.x86_64"),
            repo_id: "fedora".into(),
            from_repo_id: String::new(),
            is_installed: false,
            install_size: 1_048_576,
            download_size: 524_288,
            summary: summary.into(),
            description: String::new(),
            url: String::new(),
            license: "MIT".into(),
            reason: "user".into(),
            vendor: String::new(),
            group: String::new(),
            requires: vec![],
            provides: vec![],
            files: vec![],
        }
    }

    #[test]
    fn ranks_main_tool_above_devel_and_libs() {
        let mut pkgs = [
            sample_pkg("ripgrep-devel", "Development headers for ripgrep"),
            sample_pkg("libripgrep", "Shared library"),
            sample_pkg("ripgrep", "Fast line-oriented search tool"),
        ];
        pkgs.sort_by_key(|p| search_rank(p, "ripgrep"));
        assert_eq!(pkgs[0].name, "ripgrep");
        assert_eq!(pkgs[1].name, "ripgrep-devel");
        assert_eq!(pkgs[2].name, "libripgrep");
    }

    #[test]
    fn queue_toggle_and_partition() {
        let mut q = PendingQueue::default();
        assert!(q.toggle("btop", "x86_64", QueueAction::Install));
        assert!(q.toggle("htop", "x86_64", QueueAction::Remove));
        assert!(q.toggle("zlib", "i686", QueueAction::Install));
        assert!(q.toggle("zlib", "x86_64", QueueAction::Remove));
        assert_eq!(q.len(), 4);
        // Conflicting action on same (name, arch) replaces the previous action
        assert!(q.toggle("btop", "x86_64", QueueAction::Remove));
        assert_eq!(q.get("btop", "x86_64"), Some(QueueAction::Remove));
        // Toggling same action removes it
        assert!(!q.toggle("btop", "x86_64", QueueAction::Remove));
        assert_eq!(q.len(), 3);
        assert!(q.remove("zlib", "x86_64"));
        let (install, remove, upgrade) = q.partition();
        assert_eq!(install, vec!["zlib.i686"]);
        assert_eq!(remove, vec!["htop.x86_64"]);
        assert!(upgrade.is_empty());
    }

    #[test]
    fn low_level_and_search_visibility_rules() {
        assert!(!is_low_level_rpm("libreoffice-writer"));
        assert!(!is_low_level_rpm("librewolf"));
        assert!(!is_low_level_rpm("libvirt"));
        assert!(is_low_level_rpm("libripgrep"));
        assert!(is_low_level_rpm("gtk4-devel"));
        assert!(is_low_level_rpm("python3-pip"));

        let lib_pkg = sample_pkg("libadwaita", "Building blocks for modern GNOME apps");
        let devel_pkg = sample_pkg("gtk4-devel", "Development files for GTK4");
        assert!(should_include_in_search(&lib_pkg, "libadwaita", false));
        assert!(should_include_in_search(&devel_pkg, "gtk4-devel", false));
        assert!(!should_include_in_search(&devel_pkg, "gtk4", false));
        assert!(should_include_in_search(&devel_pkg, "gtk4", true));
    }

    #[test]
    fn search_rank_honors_explicit_technical_and_summary_tiers() {
        let mut pkgs = [
            sample_pkg("ztool", "Provides libadwaita bindings"),
            sample_pkg("libadwaita-devel", "Headers for libadwaita"),
            sample_pkg("libadwaita", "GNOME adaptive widgets"),
        ];
        pkgs.sort_by_key(|p| search_rank(p, "libadwaita"));
        assert_eq!(pkgs[0].name, "libadwaita");
        assert_eq!(pkgs[1].name, "libadwaita-devel");
        assert_eq!(pkgs[2].name, "ztool");
    }

    #[test]
    fn validates_copr_slugs_and_repo_ids() {
        assert!(is_valid_copr_slug("erikmn/dnf-ui"));
        assert!(is_valid_copr_slug("elmodos/Kram"));
        assert!(is_valid_copr_slug("@fedora-llvm-team/llvm-snapshots"));
        assert!(!is_valid_copr_slug("@/proj"));
        assert!(!is_valid_copr_slug("@-bad/proj"));
        assert!(!is_valid_copr_slug("-bad/proj"));
        assert!(!is_valid_copr_slug("bad/-proj"));
        assert!(!is_valid_copr_slug("bad"));
        assert!(!is_valid_copr_slug("a/b/c"));
        assert!(!is_valid_copr_slug("foo/bar;rm -rf"));

        assert_eq!(
            copr_slug_from_repo_id("copr:copr.fedorainfracloud.org:timlau:yumex-ng").as_deref(),
            Some("timlau/yumex-ng")
        );
        assert_eq!(
            copr_slug_from_repo_id("@copr:copr.fedorainfracloud.org:erikmn:dnf-ui").as_deref(),
            Some("erikmn/dnf-ui")
        );
        assert_eq!(copr_slug_from_repo_id("fedora"), None);
    }

    #[test]
    fn formats_copr_repo_badge() {
        let mut pkg = sample_pkg("veloce", "Package manager");
        pkg.repo_id = "copr:copr.fedorainfracloud.org:timlau:yumex-ng".into();
        assert_eq!(pkg.repo_badge(), "COPR · timlau/yumex-ng");

        pkg.is_installed = true;
        pkg.from_repo_id = "@copr:copr.fedorainfracloud.org:erikmn:dnf-ui".into();
        assert_eq!(pkg.repo_badge(), "COPR · erikmn/dnf-ui");

        pkg.from_repo_id.clear();
        pkg.repo_id = "updates".into();
        assert_eq!(pkg.repo_badge(), "updates");

        pkg.repo_id.clear();
        assert_eq!(pkg.repo_badge(), "unknown");
    }

    #[test]
    fn deserializes_dnf5daemon_json_quirks() {
        let raw = r#"{
            "name": "btop",
            "epoch": 0,
            "version": "1.4.0",
            "release": "1.fc43",
            "arch": "x86_64",
            "from_repo_id": null,
            "is_installed": true,
            "install_size": 2048,
            "download_size": null,
            "requires": null,
            "files": ["/usr/bin/btop", null]
        }"#;
        let pkg: Package = serde_json::from_str(raw).expect("tolerant package parse");
        assert_eq!(pkg.name, "btop");
        assert_eq!(pkg.epoch, "0");
        assert_eq!(pkg.from_repo_id, "");
        assert!(pkg.is_installed);
        assert_eq!(pkg.install_size, 2048);
        assert_eq!(pkg.download_size, 0);
        assert!(pkg.requires.is_empty());
        assert_eq!(pkg.files, vec!["/usr/bin/btop"]);
    }

    #[test]
    fn transaction_preview_computes_totals_and_error_threshold() {
        let items = vec![
            TransactionItemPreview {
                name: "btop".into(),
                evr: "1.4.0-1.fc43".into(),
                arch: "x86_64".into(),
                repo_id: "fedora".into(),
                action: "Install".into(),
                reason: "User".into(),
                install_size: 2000,
                download_size: 500,
            },
            TransactionItemPreview {
                name: "htop".into(),
                evr: "3.3.0-1.fc43".into(),
                arch: "x86_64".into(),
                repo_id: "@System".into(),
                action: "Remove".into(),
                reason: "User".into(),
                install_size: 800,
                download_size: 0,
            },
        ];

        let warn_preview = TransactionPreview::from_items(items.clone(), vec![], 1, false);
        assert!(!warn_preview.has_errors);
        assert!(!warn_preview.allow_erasing);
        assert_eq!(warn_preview.total_download_bytes, 500);
        assert_eq!(warn_preview.net_install_delta_bytes, 1200);

        let err_preview = TransactionPreview::from_items(items, vec!["conflict".into()], 2, true);
        assert!(err_preview.has_errors);
        assert!(err_preview.allow_erasing);
    }

    #[test]
    fn app_settings_defaults_and_roundtrip() {
        let defaults = AppSettings::default();
        assert!(defaults.user_installed_only);
        assert!(!defaults.include_low_level_search);
        assert!(!defaults.queue_mode);
        assert!(!defaults.default_allow_erasing);
        assert_eq!(defaults.update_notify_interval, NotifyInterval::Off);

        let custom = AppSettings {
            user_installed_only: false,
            updates_main_only: false,
            include_low_level_search: true,
            queue_mode: true,
            default_allow_erasing: true,
            update_notify_interval: NotifyInterval::Weekly,
        };
        let json = serde_json::to_string(&custom).unwrap();
        let parsed: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, custom);
    }

    #[test]
    fn copy_commands_reflect_install_state_and_quote_names() {
        let mut pkg = sample_pkg("btop", "Monitor");
        let labels = |cmds: &[CopyCommand]| cmds.iter().map(|c| c.label).collect::<Vec<_>>();

        let available = package_copy_commands(&pkg);
        assert!(labels(&available).contains(&"Install"));
        assert!(!labels(&available).contains(&"Remove"));
        assert!(available.iter().any(|c| c.command == "dnf5 info btop.x86_64"));
        assert!(available.iter().any(|c| c.command == "dnf5 check-update btop"));
        assert!(available.iter().any(|c| c.command == "sudo dnf5 install btop.x86_64" && c.needs_root));

        pkg.is_installed = true;
        let installed = package_copy_commands(&pkg);
        assert!(labels(&installed).contains(&"Remove"));
        assert!(!labels(&installed).contains(&"Install"));
        assert!(installed.iter().any(|c| c.command == "sudo dnf5 remove btop.x86_64"));
        assert!(installed.iter().any(|c| c.command == "rpm -ql btop"));

        // Hostile or odd names are quoted, and option-like names yield no commands.
        let mut odd = sample_pkg("a b;rm", "x");
        odd.arch = String::new();
        assert!(package_copy_commands(&odd).iter().all(|c| c.command.contains("'a b;rm'")));
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert!(package_copy_commands(&sample_pkg("--help", "x")).is_empty());
    }

    #[test]
    fn humanizes_known_errors_and_keeps_details() {
        let e = humanize_error("org.freedesktop.DBus.Error.AccessDenied: not allowed");
        assert!(e.summary.starts_with("Authorization was denied"));
        assert!(e.details.contains("AccessDenied"));
        assert!(humanize_error("Authentication cancelled").summary.contains("cancelled"));
        assert!(humanize_error("curl error: Could not resolve host").summary.contains("repository"));
        let plain = humanize_error("something unexpected");
        assert_eq!(plain.summary, plain.details);
        let long = humanize_error(&"x".repeat(500));
        assert!(long.summary.chars().count() <= 161);
        assert_eq!(long.details.len(), 500);
    }

    #[test]
    fn formats_text_helpers() {
        assert_eq!(pluralize(1, "change", "changes"), "1 change");
        assert_eq!(pluralize(0, "change", "changes"), "0 changes");
        assert_eq!(truncate_with_ellipsis("short", 10), "short");
        assert_eq!(truncate_with_ellipsis("abcdef", 3), "abc…");
        assert_eq!(format_fingerprint("ABCD1234EF"), "ABCD 1234 EF");
    }

    #[test]
    fn transaction_summary_breaks_down_actions() {
        let item = |action: &str, install_size: u64| TransactionItemPreview {
            name: "p".into(),
            evr: "1".into(),
            arch: "x86_64".into(),
            repo_id: "fedora".into(),
            action: action.into(),
            reason: String::new(),
            install_size,
            download_size: 0,
        };
        let preview = TransactionPreview::from_items(
            vec![
                item("Install", 100),
                item("Install", 100),
                item("Upgrade", 500),
                item("Remove", 200),
                item("Replaced", 450),
            ],
            vec![],
            0,
            false,
        );
        assert_eq!(
            preview.action_summary(),
            "2 to install · 1 to upgrade · 1 to remove · 1 replaced"
        );
        // Replaced must still subtract its install_size from net disk delta.
        assert_eq!(preview.net_install_delta_bytes, 50);
    }

    #[test]
    fn package_display_version_handles_version_release_evr_and_empty() {
        let mut pkg = sample_pkg("btop", "Resource monitor");
        pkg.version = "1.4.0".into();
        pkg.release = "1.fc43".into();
        pkg.evr = "1.4.0-1.fc43".into();
        assert_eq!(pkg.display_version(), "1.4.0-1.fc43");

        pkg.version.clear();
        pkg.release.clear();
        pkg.evr = "2:3.1-4.fc43".into();
        assert_eq!(pkg.display_version(), "2:3.1-4.fc43");

        pkg.version = "1.0".into();
        pkg.release.clear();
        pkg.evr = "1.0-1.fc43".into();
        assert_eq!(pkg.display_version(), "1.0-1.fc43");

        pkg.version.clear();
        pkg.evr.clear();
        assert_eq!(pkg.display_version(), "");
    }

    #[test]
    fn formats_bytes_and_signed_deltas() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(1536 * 1024), "1.5 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");

        assert_eq!(format_signed_bytes(0), "+0 B");
        assert_eq!(format_signed_bytes(2048), "+2 KB");
        assert_eq!(format_signed_bytes(-2048), "-2 KB");
    }

    #[test]
    fn contains_ascii_icase_matches_case_insensitively_and_handles_edges() {
        assert!(contains_ascii_icase("", ""));
        assert!(contains_ascii_icase("RipGrep", ""));
        assert!(!contains_ascii_icase("rg", "ripgrep"));
        assert!(contains_ascii_icase("RipGrep", "ripg"));
        assert!(contains_ascii_icase("RipGrep", "GREP"));
        assert!(contains_ascii_icase("RipGrep", "pgr"));
        assert!(!contains_ascii_icase("RipGrep", "bat"));
    }

    #[test]
    fn transaction_summary_handles_downgrade_and_reinstall() {
        let item = |action: &str, install_size: u64| TransactionItemPreview {
            name: "p".into(),
            evr: "1".into(),
            arch: "x86_64".into(),
            repo_id: "fedora".into(),
            action: action.into(),
            reason: String::new(),
            install_size,
            download_size: 0,
        };
        let preview = TransactionPreview::from_items(
            vec![
                item("Downgrade", 300),
                item("Reinstall", 150),
                item("Replaced", 400),
            ],
            vec![],
            0,
            false,
        );
        assert_eq!(
            preview.action_summary(),
            "1 to downgrade · 1 to reinstall · 1 replaced"
        );
        assert_eq!(preview.net_install_delta_bytes, 50);
    }

    #[test]
    fn atomic_write_replaces_file_without_leaving_temp_files() {
        let dir = std::env::temp_dir().join(format!("veloce-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_settings_without_notify_field_load_with_notifications_off() {
        let parsed: AppSettings = serde_json::from_str(r#"{"queue_mode":true}"#).unwrap();
        assert!(parsed.queue_mode);
        assert!(parsed.updates_main_only);
        assert_eq!(parsed.update_notify_interval, NotifyInterval::Off);
        let weekly: AppSettings =
            serde_json::from_str(r#"{"update_notify_interval":"weekly"}"#).unwrap();
        assert_eq!(weekly.update_notify_interval, NotifyInterval::Weekly);
        for interval in NotifyInterval::ALL {
            assert_eq!(NotifyInterval::from_index(interval.index()), interval);
        }
        assert_eq!(NotifyInterval::from_index(99), NotifyInterval::Off);
    }

    #[test]
    fn primary_installed_distinguishes_main_packages_from_dependencies() {
        let mut pkg = sample_pkg("wine", "Windows compatibility layer");
        pkg.is_installed = true;

        for reason in ["user", "User", "group", "external-user", "external user"] {
            pkg.reason = reason.into();
            assert!(
                pkg.is_primary_installed(),
                "expected reason '{reason}' to be primary"
            );
        }

        for reason in ["dependency", "weak-dependency", ""] {
            pkg.reason = reason.into();
            assert!(
                !pkg.is_primary_installed(),
                "expected reason '{reason}' not to be primary"
            );
        }

        pkg.is_installed = false;
        pkg.reason = "user".into();
        assert!(!pkg.is_primary_installed());
    }

    #[test]
    fn queue_toggle_batch_queues_missing_then_unqueues_all() {
        let mut q = PendingQueue::default();
        assert_eq!(q.toggle_batch(&[]), (false, 0));

        let items = vec![
            ("wine".into(), "x86_64".into(), QueueAction::Upgrade),
            ("firefox".into(), "x86_64".into(), QueueAction::Upgrade),
            ("kernel".into(), "x86_64".into(), QueueAction::Upgrade),
        ];

        assert!(q.toggle("wine", "x86_64", QueueAction::Upgrade));
        assert_eq!(q.toggle_batch(&items), (true, 2));
        assert_eq!(q.len(), 3);

        assert_eq!(q.toggle_batch(&items), (false, 3));
        assert!(q.is_empty());
    }

    #[test]
    fn is_safe_http_url_allows_only_http_and_https() {
        assert!(is_safe_http_url("http://example.org"));
        assert!(is_safe_http_url("HTTPS://FedoraProject.org/path"));
        assert!(is_safe_http_url("  https://github.com/dev-Aatif/Veloce  "));

        assert!(!is_safe_http_url(""));
        assert!(!is_safe_http_url("   "));
        assert!(!is_safe_http_url("https://"));
        assert!(!is_safe_http_url("http://"));
        assert!(!is_safe_http_url("file:///etc/passwd"));
        assert!(!is_safe_http_url("javascript:alert(1)"));
        assert!(!is_safe_http_url("ftp://example.org/pub"));
        assert!(!is_safe_http_url("mailto:user@example.org"));
        assert!(!is_safe_http_url("https://example.org/foo bar"));
        assert!(!is_safe_http_url("https://example.org/\nfoo"));
    }

    #[test]
    fn matches_and_ranks_summary_and_multi_word_search_queries() {
        let firefox = sample_pkg("firefox", "Fast, Private & Safe Web Browser");
        let gnome_term = sample_pkg("gnome-terminal", "Terminal emulator for GNOME");
        let ptyxis = sample_pkg("ptyxis", "Container oriented terminal for GNOME");
        let unrelated = sample_pkg("curl", "Command line tool for transferring data");

        assert!(matches_search_query(&firefox, "web browser"));
        assert!(matches_search_query(&firefox, "firefox browser"));
        assert!(matches_search_query(&gnome_term, "gnome terminal"));
        assert!(matches_search_query(&ptyxis, "gnome terminal"));
        assert!(!matches_search_query(&unrelated, "web browser"));
        assert!(!matches_search_query(&firefox, "   "));

        let firefox_rank = search_rank(&firefox, "firefox");
        let summary_rank = search_rank(&firefox, "web browser");
        let split_name_rank = search_rank(&gnome_term, "gnome terminal");
        let split_summary_rank = search_rank(&ptyxis, "gnome terminal");

        assert_eq!(firefox_rank.1, 0);
        assert_eq!(summary_rank.1, 3);
        assert_eq!(split_name_rank.1, 2);
        assert!(split_name_rank < split_summary_rank);
    }
}
