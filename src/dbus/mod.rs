//! D-Bus proxies for `dnf5daemon-server` (`org.rpm.dnf.v0`).
//!
//! Method names, signal names, and signatures match
//! `/usr/share/dbus-1/interfaces/org.rpm.dnf.v0.*.xml`.
//!
//! Note: `zbus::proxy` converts Rust snake_case names to PascalCase by default,
//! whereas `dnf5daemon-server` exposes lowercase/snake_case names on D-Bus.
//! Every method and signal therefore specifies `#[zbus(name = "...")]` explicitly.

use std::collections::HashMap;
use zbus::proxy;
use zbus::zvariant::{Fd, OwnedObjectPath, OwnedValue, Value};

pub type AttrMap = HashMap<String, OwnedValue>;
pub type RawTransactionItem = (String, String, String, AttrMap, AttrMap);

#[proxy(
    interface = "org.rpm.dnf.v0.SessionManager",
    default_service = "org.rpm.dnf.v0",
    default_path = "/org/rpm/dnf/v0"
)]
pub trait SessionManager {
    #[zbus(name = "open_session")]
    async fn open_session(
        &self,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;

    #[zbus(name = "close_session")]
    async fn close_session(&self, session_object_path: OwnedObjectPath) -> zbus::Result<bool>;
}

#[proxy(interface = "org.rpm.dnf.v0.Base", default_service = "org.rpm.dnf.v0")]
pub trait Base {
    #[zbus(name = "read_all_repos")]
    async fn read_all_repos(&self) -> zbus::Result<bool>;

    #[zbus(name = "clean_with_options")]
    async fn clean_with_options(
        &self,
        cache_type: &str,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<(bool, String)>;

    #[zbus(name = "reset")]
    async fn reset(&self) -> zbus::Result<(bool, String)>;

    #[zbus(signal, name = "download_add_new")]
    async fn download_add_new(
        &self,
        session_object_path: OwnedObjectPath,
        download_id: String,
        description: String,
        total_to_download: i64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "download_progress")]
    async fn download_progress(
        &self,
        session_object_path: OwnedObjectPath,
        download_id: String,
        total_to_download: i64,
        downloaded: i64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "download_end")]
    async fn download_end(
        &self,
        session_object_path: OwnedObjectPath,
        download_id: String,
        transfer_status: u32,
        message: String,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "download_mirror_failure")]
    async fn download_mirror_failure(
        &self,
        session_object_path: OwnedObjectPath,
        download_id: String,
        message: String,
        url: String,
        metadata: String,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "repo_key_import_request")]
    async fn repo_key_import_request(
        &self,
        session_object_path: OwnedObjectPath,
        key_id: String,
        user_ids: Vec<String>,
        key_fingerprint: String,
        key_url: String,
        timestamp: i64,
    ) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.rpm.dnf.v0.rpm.Rpm",
    default_service = "org.rpm.dnf.v0"
)]
pub trait Rpm {
    #[zbus(name = "list")]
    async fn list(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<Vec<AttrMap>>;

    #[zbus(name = "list_fd")]
    async fn list_fd(
        &self,
        options: HashMap<&str, Value<'_>>,
        file_descriptor: Fd<'_>,
    ) -> zbus::Result<String>;

    #[zbus(name = "install")]
    async fn install(
        &self,
        pkg_specs: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "upgrade")]
    async fn upgrade(
        &self,
        pkg_specs: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "remove")]
    async fn remove(
        &self,
        pkg_specs: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "downgrade")]
    async fn downgrade(
        &self,
        pkg_specs: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "reinstall")]
    async fn reinstall(
        &self,
        pkg_specs: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_before_begin")]
    async fn transaction_before_begin(
        &self,
        session_object_path: OwnedObjectPath,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_elem_progress")]
    async fn transaction_elem_progress(
        &self,
        session_object_path: OwnedObjectPath,
        nevra: String,
        processed: u64,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_action_start")]
    async fn transaction_action_start(
        &self,
        session_object_path: OwnedObjectPath,
        nevra: String,
        action: u32,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_action_stop")]
    async fn transaction_action_stop(
        &self,
        session_object_path: OwnedObjectPath,
        nevra: String,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_after_complete")]
    async fn transaction_after_complete(
        &self,
        session_object_path: OwnedObjectPath,
        success: bool,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_unpack_error")]
    async fn transaction_unpack_error(
        &self,
        session_object_path: OwnedObjectPath,
        nevra: String,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "transaction_script_error")]
    async fn transaction_script_error(
        &self,
        session_object_path: OwnedObjectPath,
        nevra: String,
        scriptlet_type: u32,
        return_code: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal, name = "write_to_fd_finished")]
    async fn write_to_fd_finished(
        &self,
        success: bool,
        transfer_id: String,
        error_msg: String,
    ) -> zbus::Result<()>;
}

#[proxy(interface = "org.rpm.dnf.v0.Goal", default_service = "org.rpm.dnf.v0")]
pub trait Goal {
    #[zbus(name = "resolve")]
    async fn resolve(
        &self,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<(Vec<RawTransactionItem>, u32)>;

    #[zbus(name = "get_transaction_problems_string")]
    async fn get_transaction_problems_string(&self) -> zbus::Result<Vec<String>>;

    #[zbus(name = "do_transaction")]
    async fn do_transaction(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<()>;

    #[zbus(name = "cancel")]
    async fn cancel(&self) -> zbus::Result<(bool, String)>;

    #[zbus(name = "reset")]
    async fn reset(&self) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.rpm.dnf.v0.rpm.Repo",
    default_service = "org.rpm.dnf.v0"
)]
pub trait Repo {
    #[zbus(name = "list")]
    async fn list(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<Vec<AttrMap>>;

    #[zbus(name = "enable_with_options")]
    async fn enable_with_options(
        &self,
        repo_ids: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "disable_with_options")]
    async fn disable_with_options(
        &self,
        repo_ids: &[&str],
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(name = "confirm_key_with_options")]
    async fn confirm_key_with_options(
        &self,
        key_id: &str,
        confirmed: bool,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;
}
