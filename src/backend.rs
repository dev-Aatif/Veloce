use crate::dbus::{
    BaseProxy, GoalProxy, RawTransactionItem, RepoProxy, RpmProxy, SessionManagerProxy,
};
use crate::model::{
    AppCommand, AppEvent, Package, RepoInfo, SEARCH_RESULT_LIMIT, TransactionItemPreview,
    TransactionPreview, format_bytes, is_valid_copr_slug, matches_search_query, search_rank,
    search_tokens, should_include_in_search,
};
use anyhow::{Context, Result, anyhow};
use async_channel::{Receiver, Sender};
use futures_util::{FutureExt, StreamExt};
use std::collections::{HashMap, VecDeque};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::Command;
use tracing::{error, info, warn};
use zbus::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const SUMMARY_ATTRS: &[&str] = &[
    "name",
    "version",
    "release",
    "arch",
    "evr",
    "repo_id",
    "from_repo_id",
    "is_installed",
    "summary",
    "reason",
];

const DETAIL_ATTRS: &[&str] = &[
    "name",
    "epoch",
    "version",
    "release",
    "arch",
    "evr",
    "nevra",
    "repo_id",
    "from_repo_id",
    "is_installed",
    "install_size",
    "download_size",
    "summary",
    "description",
    "url",
    "license",
    "reason",
    "requires",
    "files",
];

macro_rules! retry_on_session_err {
    ($self:expr, $op:expr) => {{
        match $op.await {
            Ok(val) => Ok(val),
            Err(err) if is_session_error(&err) => {
                warn!(?err, "dnf5daemon session lost; recovering connection and retrying");
                $self.recover_session().await?;
                $op.await
            }
            Err(err) => Err(err),
        }
    }};
}

/// Spawns the background Tokio runtime thread that owns the `dnf5daemon` D-Bus connection.
pub fn spawn_backend(cmd_rx: Receiver<AppCommand>, evt_tx: Sender<AppEvent>) {
    std::thread::Builder::new()
        .name("veloce-dnf5-backend".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("failed to create tokio runtime");

            rt.block_on(async move {
                let mut worker = BackendWorker::new(evt_tx.clone());
                if let Err(err) = worker.ensure_session().await {
                    let msg = format!("Could not connect to dnf5daemon-server: {err:#}");
                    error!("{msg}");
                    let _ = evt_tx.send(AppEvent::BackendDisconnected(msg)).await;
                } else {
                    let _ = evt_tx.send(AppEvent::BackendReady).await;
                }

                let mut deferred: VecDeque<AppCommand> = VecDeque::new();
                loop {
                    while let Ok(queued) = cmd_rx.try_recv() {
                        enqueue_coalesced(&mut deferred, queued);
                    }
                    let cmd = match deferred.pop_front() {
                        Some(c) => c,
                        None => match cmd_rx.recv().await {
                            Ok(c) => c,
                            Err(_) => break,
                        },
                    };

                    let _ = evt_tx.send(AppEvent::Busy(true)).await;
                    if let Err(err) = worker.handle_command(cmd, &cmd_rx, &mut deferred).await {
                        error!(?err, "backend command failed");
                        let msg = format!("{err:#}");
                        if is_session_error(&err)
                            || msg.contains("open_session failed")
                            || msg.contains("failed to connect to system D-Bus")
                        {
                            deferred.clear();
                            worker.conn = None;
                            worker.session_path = None;
                            worker.search_catalog = None;
                            let _ = evt_tx.send(AppEvent::BackendDisconnected(msg)).await;
                        } else {
                            let _ = evt_tx.send(AppEvent::Error(msg)).await;
                        }
                    }
                    let _ = evt_tx.send(AppEvent::Busy(false)).await;
                    let _ = evt_tx.send(AppEvent::BusyStatus(None)).await;
                }

                worker.close_session().await;
            });
        })
        .expect("failed to spawn backend thread");
}

struct BackendWorker {
    conn: Option<Connection>,
    session_path: Option<OwnedObjectPath>,
    evt_tx: Sender<AppEvent>,
    search_catalog: Option<Vec<Package>>,
}

impl BackendWorker {
    fn new(evt_tx: Sender<AppEvent>) -> Self {
        Self {
            conn: None,
            session_path: None,
            evt_tx,
            search_catalog: None,
        }
    }

    async fn ensure_session(&mut self) -> Result<(Connection, OwnedObjectPath)> {
        if let (Some(conn), Some(path)) = (&self.conn, &self.session_path) {
            return Ok((conn.clone(), path.clone()));
        }

        let conn = match &self.conn {
            Some(c) => c.clone(),
            None => {
                let c = Connection::system()
                    .await
                    .context("failed to connect to system D-Bus")?;
                self.conn = Some(c.clone());
                c
            }
        };

        let mgr = SessionManagerProxy::new(&conn)
            .await
            .context("failed to create SessionManager proxy")?;

        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("load_system_repo", Value::from(true));
        opts.insert("load_available_repos", Value::from(true));

        let path = mgr
            .open_session(opts)
            .await
            .context("SessionManager.open_session failed (is dnf5daemon-server installed?)")?;
        info!(%path, "opened dnf5daemon session");
        self.session_path = Some(path.clone());
        Ok((conn, path))
    }

    async fn reset_session(&mut self) -> Result<()> {
        self.close_session().await;
        let _ = self.ensure_session().await?;
        Ok(())
    }

    async fn recover_session(&mut self) -> Result<()> {
        self.close_session().await;
        self.conn = None;
        self.session_path = None;
        self.search_catalog = None;
        let _ = self.ensure_session().await?;
        Ok(())
    }

    async fn close_session(&mut self) {
        if let (Some(conn), Some(path)) = (self.conn.as_ref(), self.session_path.take())
            && let Ok(mgr) = SessionManagerProxy::new(conn).await
        {
            let _ = mgr.close_session(path).await;
        }
    }

    async fn handle_command(
        &mut self,
        cmd: AppCommand,
        cmd_rx: &Receiver<AppCommand>,
        deferred: &mut VecDeque<AppCommand>,
    ) -> Result<()> {
        match cmd {
            AppCommand::Reconnect => {
                self.close_session().await;
                self.conn = None;
                self.session_path = None;
                self.search_catalog = None;
                match self.ensure_session().await {
                    Ok(_) => {
                        let _ = self.evt_tx.send(AppEvent::BackendReady).await;
                        let _ = self
                            .evt_tx
                            .send(AppEvent::Toast("Connected to dnf5daemon-server".into()))
                            .await;
                    }
                    Err(err) => {
                        let _ = self
                            .evt_tx
                            .send(AppEvent::BackendDisconnected(format!(
                                "Reconnect failed: {err:#}"
                            )))
                            .await;
                    }
                }
            }
            AppCommand::Search {
                query,
                include_low_level,
            } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Searching packages…".into())))
                    .await;
                let packages =
                    retry_on_session_err!(self, self.search_packages(&query, include_low_level))?;
                let _ = self
                    .evt_tx
                    .send(AppEvent::SearchResults { query, packages })
                    .await;
            }
            AppCommand::FetchPackageDetails {
                name,
                arch,
                updates_only,
                prefer_installed,
            } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some(format!("Loading {name}…"))))
                    .await;
                match retry_on_session_err!(
                    self,
                    self.fetch_details(&name, &arch, updates_only, prefer_installed)
                )? {
                    Some(pkg) => {
                        let _ = self
                            .evt_tx
                            .send(AppEvent::PackageDetails(Box::new(pkg)))
                            .await;
                    }
                    None => {
                        let _ = self
                            .evt_tx
                            .send(AppEvent::PackageDetailsNotFound { name, arch })
                            .await;
                    }
                }
            }
            AppCommand::LoadUpdates => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Checking updates…".into())))
                    .await;
                let updates = retry_on_session_err!(self, self.list_updates())?;
                let _ = self.evt_tx.send(AppEvent::UpdatesLoaded(updates)).await;
            }
            AppCommand::LoadInstalled => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Loading installed RPMs…".into())))
                    .await;
                let installed = retry_on_session_err!(self, self.list_installed())?;
                let _ = self
                    .evt_tx
                    .send(AppEvent::InstalledLoaded(installed))
                    .await;
            }
            AppCommand::LoadRepos => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Loading repositories…".into())))
                    .await;
                let repos = retry_on_session_err!(self, self.list_repos())?;
                let _ = self.evt_tx.send(AppEvent::ReposLoaded(repos)).await;
            }
            AppCommand::ToggleRepo { repo_id, enable } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some(format!("Updating {repo_id}…"))))
                    .await;
                if let Err(err) = retry_on_session_err!(self, self.toggle_repo(&repo_id, enable)) {
                    if let Ok(repos) = self.list_repos().await {
                        let _ = self.evt_tx.send(AppEvent::ReposLoaded(repos)).await;
                    }
                    return Err(err);
                }
                self.search_catalog = None;
                let repos = retry_on_session_err!(self, self.list_repos())?;
                let _ = self.evt_tx.send(AppEvent::ReposLoaded(repos)).await;
                let state = if enable { "Enabled" } else { "Disabled" };
                let _ = self
                    .evt_tx
                    .send(AppEvent::Toast(format!("{state} repository {repo_id}")))
                    .await;
            }
            AppCommand::AddCopr { slug } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some(format!("Enabling COPR {slug}…"))))
                    .await;
                self.run_copr_command("enable", &slug).await?;
                self.search_catalog = None;
                self.reset_session().await?;
                let repos = retry_on_session_err!(self, self.list_repos())?;
                let _ = self.evt_tx.send(AppEvent::ReposLoaded(repos)).await;
                let _ = self
                    .evt_tx
                    .send(AppEvent::CoprAdded(slug.trim().to_string()))
                    .await;
                let _ = self
                    .evt_tx
                    .send(AppEvent::Toast(format!("Enabled COPR {}", slug.trim())))
                    .await;
            }
            AppCommand::RemoveCopr { slug } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some(format!("Removing COPR {slug}…"))))
                    .await;
                self.run_copr_command("remove", &slug).await?;
                self.search_catalog = None;
                self.reset_session().await?;
                let repos = retry_on_session_err!(self, self.list_repos())?;
                let _ = self.evt_tx.send(AppEvent::ReposLoaded(repos)).await;
                let _ = self
                    .evt_tx
                    .send(AppEvent::Toast(format!("Removed COPR {}", slug.trim())))
                    .await;
            }
            AppCommand::PrepareTransaction {
                install,
                remove,
                upgrade,
                allow_erasing,
            } => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Resolving dependencies…".into())))
                    .await;
                let preview = retry_on_session_err!(
                    self,
                    self.prepare_transaction(&install, &remove, &upgrade, allow_erasing)
                )?;
                let _ = self
                    .evt_tx
                    .send(AppEvent::TransactionPrepared(preview))
                    .await;
            }
            AppCommand::ExecutePreparedTransaction => {
                self.execute_transaction(cmd_rx, deferred).await?;
            }
            AppCommand::CancelTransaction => {
                let (conn, path) = self.ensure_session().await?;
                let goal = GoalProxy::builder(&conn).path(path)?.build().await?;
                let (ok, msg) = goal.cancel().await?;
                if !ok {
                    let _ = self
                        .evt_tx
                        .send(AppEvent::Toast(format!("Could not cancel: {msg}")))
                        .await;
                }
            }
            AppCommand::ConfirmRepoKey { key_id, confirmed } => {
                let (conn, path) = self.ensure_session().await?;
                let repo = RepoProxy::builder(&conn).path(path)?.build().await?;
                let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
                opts.insert("interactive", Value::from(true));
                repo.confirm_key_with_options(&key_id, confirmed, opts)
                    .await?;
            }
            AppCommand::ResetGoal => {
                let (conn, path) = self.ensure_session().await?;
                let goal = GoalProxy::builder(&conn).path(path)?.build().await?;
                goal.reset().await?;
            }
            AppCommand::RefreshMetadata => {
                let _ = self
                    .evt_tx
                    .send(AppEvent::BusyStatus(Some("Refreshing metadata…".into())))
                    .await;
                retry_on_session_err!(self, self.expire_metadata_cache())?;
                self.search_catalog = None;
                self.reset_session().await?;
                let _ = self
                    .evt_tx
                    .send(AppEvent::Toast("Repository metadata refreshed".into()))
                    .await;
            }
        }
        Ok(())
    }

    async fn expire_metadata_cache(&mut self) -> Result<()> {
        let (conn, path) = self.ensure_session().await?;
        let base = BaseProxy::builder(&conn).path(path)?.build().await?;
        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("interactive", Value::from(true));
        let (ok, err) = base.clean_with_options("expire-cache", opts).await?;
        if !ok {
            return Err(anyhow!("Failed to refresh metadata: {err}"));
        }
        Ok(())
    }

    async fn query_packages_fd(
        &mut self,
        scope: &str,
        patterns: &[&str],
        attrs: &[&str],
        latest_limit: Option<i32>,
        with_binaries: bool,
    ) -> Result<Vec<Package>> {
        let (conn, path) = self.ensure_session().await?;
        let rpm = RpmProxy::builder(&conn).path(path.clone())?.build().await?;
        let mut fd_finished = rpm.receive_write_to_fd_finished().await?;

        let (read_sock, write_sock) =
            UnixStream::pair().context("failed to allocate stream pair for list_fd")?;

        let attr_vec: Vec<String> = attrs.iter().map(|s| (*s).to_string()).collect();
        let pattern_vec: Vec<String> = patterns.iter().map(|s| (*s).to_string()).collect();

        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("package_attrs", Value::from(attr_vec));
        opts.insert("scope", Value::from(scope));
        opts.insert("with_src", Value::from(false));
        opts.insert("icase", Value::from(true));
        if !pattern_vec.is_empty() {
            opts.insert("patterns", Value::from(pattern_vec));
            opts.insert("with_provides", Value::from(false));
            opts.insert("with_filenames", Value::from(false));
            opts.insert("with_binaries", Value::from(with_binaries));
        }
        if let Some(limit) = latest_limit {
            opts.insert("latest-limit", Value::from(limit));
        }

        // Spawn reader concurrently so dnf5daemon never blocks on a full socket buffer.
        let reader_handle = tokio::spawn(async move {
            let mut lines = BufReader::new(read_sock).lines();
            let mut out = Vec::new();
            while let Some(line) = lines.next_line().await? {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Package>(trimmed) {
                    Ok(pkg) => out.push(pkg),
                    Err(err) => warn!(?err, "skipping malformed package JSON line"),
                }
            }
            Ok::<Vec<Package>, anyhow::Error>(out)
        });

        let call_res = {
            let fd = zbus::zvariant::Fd::from(write_sock.as_fd());
            rpm.list_fd(opts, fd).await
        };
        // Drop write end immediately so EOF propagates once dnf5daemon closes its duplicate.
        drop(write_sock);

        let transfer_id = match call_res {
            Ok(id) => id,
            Err(err) => {
                reader_handle.abort();
                return Err(err).context("rpm.Rpm.list_fd failed");
            }
        };

        let pkgs = reader_handle
            .await
            .context("list_fd reader task panicked")??;

        // Verify dnf5daemon completed the FD transfer cleanly (signals arrive in order).
        let wait_signal = tokio::time::timeout(Duration::from_secs(1), async {
            while let Some(sig) = fd_finished.next().await {
                if let Ok(args) = sig.args()
                    && args.transfer_id == transfer_id
                {
                    return Some((args.success, args.error_msg));
                }
            }
            None
        })
        .await;

        match wait_signal {
            Ok(Some((false, error_msg))) => {
                return Err(anyhow!("list_fd transfer failed: {error_msg}"));
            }
            Err(_) => {
                warn!(%transfer_id, "timed out waiting for write_to_fd_finished signal");
            }
            _ => {}
        }

        Ok(pkgs)
    }

    async fn search_packages(
        &mut self,
        query: &str,
        include_low_level: bool,
    ) -> Result<Vec<Package>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        if trimmed.starts_with('/') {
            let glob = format!("*{trimmed}*");
            let pkgs = self
                .query_packages_fd("all", &[&glob], SUMMARY_ATTRS, Some(1), true)
                .await?;
            let mut results: Vec<Package> = deduplicate_packages(pkgs)
                .into_iter()
                .filter(|p| should_include_in_search(p, trimmed, include_low_level))
                .collect();
            results.sort_by_key(|p| search_rank(p, trimmed));
            results.truncate(SEARCH_RESULT_LIMIT);
            return Ok(results);
        }

        if self.search_catalog.is_none() {
            match self
                .query_packages_fd("all", &[], SUMMARY_ATTRS, Some(1), false)
                .await
            {
                Ok(pkgs) => {
                    self.search_catalog = Some(deduplicate_packages(pkgs));
                }
                Err(err) if is_session_error(&err) => return Err(err),
                Err(err) => {
                    warn!(?err, "catalog refresh failed; falling back to glob search");
                    let tokens = search_tokens(trimmed);
                    let glob = format!("*{}*", tokens.join("*"));
                    let pkgs = self
                        .query_packages_fd("all", &[&glob], SUMMARY_ATTRS, Some(1), false)
                        .await?;
                    let deduped = deduplicate_packages(pkgs);
                    return Ok(filter_and_rank_search(&deduped, trimmed, include_low_level));
                }
            }
        }

        let catalog = self.search_catalog.as_deref().unwrap_or(&[]);
        Ok(filter_and_rank_search(catalog, trimmed, include_low_level))
    }

    async fn query_matching_packages(
        &mut self,
        scope: &str,
        name: &str,
        arch: &str,
        latest_limit: Option<i32>,
    ) -> Result<Vec<Package>> {
        let mut pkgs = self
            .query_packages_fd(scope, &[name], DETAIL_ATTRS, latest_limit, false)
            .await?;
        pkgs.retain(|p| p.name == name && (arch.is_empty() || p.arch == arch));
        Ok(pkgs)
    }

    async fn fetch_details(
        &mut self,
        name: &str,
        arch: &str,
        updates_only: bool,
        prefer_installed: bool,
    ) -> Result<Option<Package>> {
        if updates_only {
            let up = self
                .query_matching_packages("upgrades", name, arch, Some(1))
                .await?
                .into_iter()
                .next();
            let inst = self
                .query_matching_packages("installed", name, arch, None)
                .await?
                .into_iter()
                .next();
            return Ok(merge_package_details(inst, up, false));
        }

        if prefer_installed {
            let inst = self
                .query_matching_packages("installed", name, arch, None)
                .await?
                .into_iter()
                .next();
            if inst.is_some() {
                let up = self
                    .query_matching_packages("upgrades", name, arch, Some(1))
                    .await?
                    .into_iter()
                    .next();
                return Ok(merge_package_details(inst, up, true));
            }
        }

        let mut pkgs = self
            .query_matching_packages("all", name, arch, Some(1))
            .await?;
        pkgs.sort_by_key(|p| {
            let installed_rank = if prefer_installed {
                !p.is_installed
            } else {
                p.is_installed
            };
            (installed_rank, !arch.is_empty() && p.arch != arch)
        });
        Ok(pkgs.into_iter().next())
    }

    async fn list_updates(&mut self) -> Result<Vec<Package>> {
        let mut updates = self
            .query_packages_fd("upgrades", &[], SUMMARY_ATTRS, Some(1), false)
            .await?;
        updates.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.arch.cmp(&b.arch)));
        Ok(updates)
    }

    async fn list_installed(&mut self) -> Result<Vec<Package>> {
        let mut installed = self
            .query_packages_fd("installed", &[], SUMMARY_ATTRS, None, false)
            .await?;
        installed.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.arch.cmp(&b.arch)));
        Ok(installed)
    }

    async fn list_repos(&mut self) -> Result<Vec<RepoInfo>> {
        let (conn, path) = self.ensure_session().await?;
        let repo = RepoProxy::builder(&conn).path(path)?.build().await?;
        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("enable_disable", Value::from("all"));
        opts.insert(
            "repo_attrs",
            Value::from(vec![
                "id".to_string(),
                "name".to_string(),
                "enabled".to_string(),
            ]),
        );

        let raw_repos = repo.list(opts).await.context("rpm.Repo.list failed")?;
        let mut out: Vec<RepoInfo> = raw_repos
            .into_iter()
            .filter_map(|map| {
                let id = get_string(&map, "id")?;
                let name = get_string(&map, "name").unwrap_or_else(|| id.clone());
                let enabled = get_bool(&map, "enabled").unwrap_or(false);
                Some(RepoInfo::from_id(id, name, enabled))
            })
            .collect();

        out.sort_by_key(|a| (!a.enabled, a.id.clone()));
        Ok(out)
    }

    async fn toggle_repo(&mut self, repo_id: &str, enable: bool) -> Result<()> {
        let (conn, path) = self.ensure_session().await?;
        let repo = RepoProxy::builder(&conn).path(path)?.build().await?;
        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("interactive", Value::from(true));
        if enable {
            repo.enable_with_options(&[repo_id], opts).await?;
        } else {
            repo.disable_with_options(&[repo_id], opts).await?;
        }
        // Reopen session so package queries reflect the updated repo state.
        self.reset_session().await?;
        Ok(())
    }

    async fn run_copr_command(&self, subcommand: &str, slug: &str) -> Result<()> {
        let clean = slug.trim();
        if !is_valid_copr_slug(clean) {
            return Err(anyhow!(
                "Invalid COPR slug '{clean}'. Expected format: owner/project"
            ));
        }
        let output = tokio::time::timeout(
            Duration::from_secs(120),
            Command::new("pkexec")
                .args(["dnf5", "copr", subcommand, "-y", "--", clean])
                .output(),
        )
        .await
        .map_err(|_| anyhow!("COPR {subcommand} {clean} timed out after 120s"))?
        .context("failed to run pkexec dnf5 copr")?;

        if !output.status.success() {
            if output.status.code() == Some(126) {
                return Err(anyhow!("Authentication cancelled"));
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                anyhow!(
                    "pkexec dnf5 copr {subcommand} {clean} exited with {}",
                    output.status
                )
            } else {
                anyhow!("COPR {subcommand} failed: {stderr}")
            });
        }
        Ok(())
    }

    async fn prepare_transaction(
        &mut self,
        install: &[String],
        remove: &[String],
        upgrade: &[String],
        allow_erasing: bool,
    ) -> Result<TransactionPreview> {
        let (conn, path) = self.ensure_session().await?;
        let rpm = RpmProxy::builder(&conn).path(path.clone())?.build().await?;
        let goal = GoalProxy::builder(&conn).path(path)?.build().await?;
        goal.reset().await?;

        let resolve_res: Result<TransactionPreview> = async {
            let mut action_opts: HashMap<&str, Value<'_>> = HashMap::new();
            action_opts.insert("interactive", Value::from(true));

            if !install.is_empty() {
                let specs: Vec<&str> = install.iter().map(String::as_str).collect();
                rpm.install(&specs, action_opts.clone()).await?;
            }
            if !remove.is_empty() {
                let specs: Vec<&str> = remove.iter().map(String::as_str).collect();
                rpm.remove(&specs, HashMap::new()).await?;
            }
            if !upgrade.is_empty() {
                let specs: Vec<&str> = upgrade.iter().map(String::as_str).collect();
                rpm.upgrade(&specs, action_opts).await?;
            }

            let mut resolve_opts: HashMap<&str, Value<'_>> = HashMap::new();
            resolve_opts.insert("allow_erasing", Value::from(allow_erasing));
            resolve_opts.insert("interactive", Value::from(true));

            let (raw_items, result_code) = goal.resolve(resolve_opts).await?;
            let problems = if result_code > 0 {
                goal.get_transaction_problems_string()
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            let items = raw_items
                .into_iter()
                .filter_map(parse_transaction_item)
                .collect();

            Ok(TransactionPreview::from_items(
                items,
                problems,
                result_code,
                allow_erasing,
            ))
        }
        .await;

        if resolve_res.is_err() {
            let _ = goal.reset().await;
        }
        resolve_res
    }

    async fn execute_transaction(
        &mut self,
        cmd_rx: &Receiver<AppCommand>,
        deferred: &mut VecDeque<AppCommand>,
    ) -> Result<()> {
        let (conn, path) = self.ensure_session().await?;
        let base = BaseProxy::builder(&conn).path(path.clone())?.build().await?;
        let rpm = RpmProxy::builder(&conn).path(path.clone())?.build().await?;
        let goal = GoalProxy::builder(&conn).path(path.clone())?.build().await?;
        let repo = RepoProxy::builder(&conn).path(path.clone())?.build().await?;

        let mut dl_add = base.receive_download_add_new().await?;
        let mut dl_progress = base.receive_download_progress().await?;
        let mut dl_end = base.receive_download_end().await?;
        let mut dl_mirror_fail = base.receive_download_mirror_failure().await?;
        let mut key_req = base.receive_repo_key_import_request().await?;

        let mut before_begin = rpm.receive_transaction_before_begin().await?;
        let mut action_start = rpm.receive_transaction_action_start().await?;
        let mut elem_progress = rpm.receive_transaction_elem_progress().await?;
        let mut unpack_error = rpm.receive_transaction_unpack_error().await?;
        let mut script_error = rpm.receive_transaction_script_error().await?;
        let mut after_complete = rpm.receive_transaction_after_complete().await?;

        let mut dl_names: HashMap<String, String> = HashMap::new();
        let mut dl_sizes: HashMap<String, (i64, i64)> = HashMap::new();
        let mut dl_started: Option<Instant> = None;
        let mut last_dl_emit: Option<Instant> = None;
        let mut last_fraction: f64 = 0.05;
        let mut saw_after_complete: Option<bool> = None;
        let mut runtime_errors: Vec<String> = Vec::new();

        let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
        opts.insert("interactive", Value::from(true));
        opts.insert("comment", Value::from("Veloce package transaction"));

        let do_tx_fut = goal.do_transaction(opts);
        tokio::pin!(do_tx_fut);

        let exec_result: zbus::Result<()> = loop {
            tokio::select! {
                res = &mut do_tx_fut => {
                    break res;
                }
                Some(sig) = dl_add.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let desc = if args.description.is_empty() {
                            args.download_id.clone()
                        } else {
                            args.description.clone()
                        };
                        dl_names.insert(args.download_id.clone(), desc.clone());
                        dl_sizes.insert(args.download_id, (0, args.total_to_download.max(0)));
                        let started = *dl_started.get_or_insert_with(Instant::now);
                        last_dl_emit = Some(Instant::now());
                        let (sum_dl, sum_tot) = sum_download_sizes(&dl_sizes);
                        let elapsed_secs = started.elapsed().as_secs_f64();
                        let speed_bps = if sum_dl > 0 && elapsed_secs >= 0.5 {
                            Some((sum_dl as f64 / elapsed_secs) as u64)
                        } else {
                            None
                        };
                        let status = format_download_status(&desc, sum_dl, sum_tot, speed_bps);
                        let _ = self.evt_tx.send(AppEvent::TransactionProgress {
                            fraction: last_fraction,
                            status,
                        }).await;
                    }
                }
                Some(sig) = dl_progress.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let total = args.total_to_download.max(0);
                        let downloaded = args.downloaded.max(0);
                        dl_sizes.insert(args.download_id.clone(), (downloaded, total));
                        let (sum_dl, sum_tot) = sum_download_sizes(&dl_sizes);
                        let ratio = if sum_tot > 0 {
                            (sum_dl as f64 / sum_tot as f64).clamp(0.0, 1.0)
                        } else {
                            0.1
                        };
                        let frac = (0.5 * ratio).max(last_fraction).clamp(0.0, 0.5);
                        last_fraction = frac;

                        let started = *dl_started.get_or_insert_with(Instant::now);
                        let is_complete = sum_tot > 0 && sum_dl >= sum_tot;
                        let should_emit = is_complete
                            || last_dl_emit
                                .is_none_or(|t| t.elapsed() >= Duration::from_millis(80));
                        if should_emit {
                            let elapsed_secs = started.elapsed().as_secs_f64();
                            let speed_bps = if sum_dl > 0 && elapsed_secs >= 0.5 {
                                Some((sum_dl as f64 / elapsed_secs) as u64)
                            } else {
                                None
                            };
                            let label = dl_names
                                .get(&args.download_id)
                                .map(String::as_str)
                                .unwrap_or(&args.download_id);
                            let status = format_download_status(label, sum_dl, sum_tot, speed_bps);
                            let _ = self.evt_tx.try_send(AppEvent::TransactionProgress {
                                fraction: frac,
                                status,
                            });
                            last_dl_emit = Some(Instant::now());
                        }
                    }
                }
                Some(sig) = dl_end.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        apply_download_end(&mut dl_sizes, &args.download_id, args.transfer_status);
                        dl_names.remove(&args.download_id);
                        if args.transfer_status == 2 {
                            let msg = if args.message.is_empty() {
                                format!("Download failed ({})", args.download_id)
                            } else {
                                args.message
                            };
                            warn!(id = %args.download_id, %msg, "download error");
                            runtime_errors.push(msg);
                        }
                    }
                }
                Some(sig) = dl_mirror_fail.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        warn!(url = %args.url, msg = %args.message, "mirror failure");
                        let _ = self.evt_tx.send(AppEvent::TransactionProgress {
                            fraction: last_fraction,
                            status: format!("Mirror failed ({}); trying next…", args.download_id),
                        }).await;
                    }
                }
                Some(sig) = key_req.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let _ = self.evt_tx.send(AppEvent::KeyImportRequest {
                            key_id: args.key_id,
                            user_ids: args.user_ids,
                            fingerprint: args.key_fingerprint,
                            url: args.key_url,
                        }).await;
                    }
                }
                Some(sig) = before_begin.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        last_fraction = last_fraction.max(0.5);
                        let _ = self.evt_tx.send(AppEvent::TransactionPhaseUncancellable).await;
                        let _ = self.evt_tx.send(AppEvent::TransactionProgress {
                            fraction: last_fraction,
                            status: "Preparing RPM transaction…".into(),
                        }).await;
                    }
                }
                Some(sig) = action_start.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let _ = self.evt_tx.send(AppEvent::TransactionProgress {
                            fraction: last_fraction,
                            status: format!("Processing {}", args.nevra),
                        }).await;
                    }
                }
                Some(sig) = elem_progress.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let frac = if args.total > 0 {
                            0.5 + 0.5 * (args.processed as f64 / args.total as f64)
                        } else {
                            0.75
                        };
                        let clamped = frac.max(last_fraction).clamp(0.5, 1.0);
                        last_fraction = clamped;
                        let pct = if args.total > 0 {
                            ((args.processed as f64 / args.total as f64) * 100.0).clamp(0.0, 100.0)
                        } else {
                            50.0
                        };
                        let _ = self.evt_tx.send(AppEvent::TransactionProgress {
                            fraction: clamped,
                            status: format!("Applying {} · {}/{} ({pct:.0}%)", args.nevra, args.processed, args.total),
                        }).await;
                    }
                }
                Some(sig) = unpack_error.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let msg = format!("Failed to unpack {}", args.nevra);
                        error!("{msg}");
                        runtime_errors.push(msg.clone());
                        let _ = self.evt_tx.send(AppEvent::Toast(msg)).await;
                    }
                }
                Some(sig) = script_error.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        let msg = format!(
                            "Scriptlet error in {} (exit {})",
                            args.nevra, args.return_code
                        );
                        warn!("{msg}");
                        runtime_errors.push(msg.clone());
                        let _ = self.evt_tx.send(AppEvent::Toast(msg)).await;
                    }
                }
                Some(sig) = after_complete.next() => {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        saw_after_complete = Some(args.success);
                    }
                }
                Ok(cmd) = cmd_rx.recv() => {
                    match cmd {
                        AppCommand::CancelTransaction => {
                            let conn_c = conn.clone();
                            let path_c = path.clone();
                            let evt_c = self.evt_tx.clone();
                            tokio::spawn(async move {
                                match GoalProxy::builder(&conn_c).path(path_c) {
                                    Ok(builder) => match builder.build().await {
                                        Ok(proxy) => match proxy.cancel().await {
                                            Ok((true, _)) => {
                                                let _ = evt_c
                                                    .send(AppEvent::Toast("Cancelling transaction…".into()))
                                                    .await;
                                            }
                                            Ok((false, msg)) => {
                                                let _ = evt_c
                                                    .send(AppEvent::Toast(format!("Could not cancel: {msg}")))
                                                    .await;
                                            }
                                            Err(err) => {
                                                let _ = evt_c
                                                    .send(AppEvent::Toast(format!("Cancel failed: {err}")))
                                                    .await;
                                            }
                                        },
                                        Err(err) => {
                                            let _ = evt_c
                                                .send(AppEvent::Toast(format!("Cancel failed: {err}")))
                                                .await;
                                        }
                                    },
                                    Err(err) => {
                                        let _ = evt_c
                                            .send(AppEvent::Toast(format!("Cancel failed: {err}")))
                                            .await;
                                    }
                                }
                            });
                        }
                        AppCommand::ConfirmRepoKey { key_id, confirmed } => {
                            let mut key_opts: HashMap<&str, Value<'_>> = HashMap::new();
                            key_opts.insert("interactive", Value::from(true));
                            if let Err(err) = repo.confirm_key_with_options(&key_id, confirmed, key_opts).await {
                                let msg = format!("Failed to confirm GPG key: {err}");
                                warn!("{msg}");
                                runtime_errors.push(msg.clone());
                                let _ = self.evt_tx.send(AppEvent::Toast(msg)).await;
                            }
                        }
                        AppCommand::Search { .. }
                        | AppCommand::FetchPackageDetails { .. }
                        | AppCommand::LoadUpdates
                        | AppCommand::LoadInstalled
                        | AppCommand::LoadRepos => {
                            enqueue_coalesced(deferred, cmd);
                        }
                        _ => {
                            let _ = self.evt_tx.send(AppEvent::Toast("Wait for the active transaction to finish".into())).await;
                        }
                    }
                }
            }
        };

        let _ = goal.reset().await;

        let success = match exec_result {
            Ok(()) => {
                if saw_after_complete.is_none() {
                    let deadline = tokio::time::sleep(Duration::from_millis(1500));
                    tokio::pin!(deadline);
                    loop {
                        tokio::select! {
                            _ = &mut deadline => break,
                            Some(sig) = dl_end.next() => {
                                if let Ok(args) = sig.args()
                                    && args.session_object_path.as_str() == path.as_str()
                                    && args.transfer_status == 2
                                {
                                    let msg = if args.message.is_empty() {
                                        format!("Download failed ({})", args.download_id)
                                    } else {
                                        args.message
                                    };
                                    runtime_errors.push(msg);
                                }
                            }
                            Some(sig) = unpack_error.next() => {
                                if let Ok(args) = sig.args()
                                    && args.session_object_path.as_str() == path.as_str()
                                {
                                    runtime_errors.push(format!("Failed to unpack {}", args.nevra));
                                }
                            }
                            Some(sig) = script_error.next() => {
                                if let Ok(args) = sig.args()
                                    && args.session_object_path.as_str() == path.as_str()
                                {
                                    runtime_errors.push(format!(
                                        "Scriptlet error in {} (exit {})",
                                        args.nevra, args.return_code
                                    ));
                                }
                            }
                            Some(sig) = after_complete.next() => {
                                if let Ok(args) = sig.args()
                                    && args.session_object_path.as_str() == path.as_str()
                                {
                                    saw_after_complete = Some(args.success);
                                    break;
                                }
                            }
                        }
                    }
                }
                while let Some(Some(sig)) = dl_end.next().now_or_never() {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                        && args.transfer_status == 2
                    {
                        let msg = if args.message.is_empty() {
                            format!("Download failed ({})", args.download_id)
                        } else {
                            args.message
                        };
                        runtime_errors.push(msg);
                    }
                }
                while let Some(Some(sig)) = unpack_error.next().now_or_never() {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        runtime_errors.push(format!("Failed to unpack {}", args.nevra));
                    }
                }
                while let Some(Some(sig)) = script_error.next().now_or_never() {
                    if let Ok(args) = sig.args()
                        && args.session_object_path.as_str() == path.as_str()
                    {
                        runtime_errors.push(format!(
                            "Scriptlet error in {} (exit {})",
                            args.nevra, args.return_code
                        ));
                    }
                }
                saw_after_complete.unwrap_or(true)
            }
            Err(err) => {
                let anyhow_err = anyhow!("{err}");
                if is_session_error(&anyhow_err) {
                    self.conn = None;
                    self.session_path = None;
                    self.search_catalog = None;
                    return Err(anyhow_err);
                }
                self.search_catalog = None;
                let _ = self.reset_session().await;
                let message = format!("Transaction failed: {err}");
                let details = if runtime_errors.is_empty() {
                    message.clone()
                } else {
                    format!("{message}\n{}", runtime_errors.join("\n"))
                };
                let _ = self
                    .evt_tx
                    .send(AppEvent::TransactionFinished {
                        rpm_applied: false,
                        message,
                        error_details: Some(details),
                    })
                    .await;
                return Ok(());
            }
        };

        // Reopen session so system repo reflects newly installed/removed packages.
        self.search_catalog = None;
        let _ = self.reset_session().await;

        let (message, error_details) = if success && runtime_errors.is_empty() {
            ("Transaction completed successfully".into(), None)
        } else if !runtime_errors.is_empty() {
            (
                format!("Transaction finished with warnings: {}", runtime_errors[0]),
                Some(runtime_errors.join("\n")),
            )
        } else {
            let msg = "Transaction completed with errors".to_string();
            (msg.clone(), Some(msg))
        };

        let _ = self
            .evt_tx
            .send(AppEvent::TransactionFinished {
                rpm_applied: success,
                message,
                error_details,
            })
            .await;

        Ok(())
    }
}

fn sum_download_sizes(dl_sizes: &HashMap<String, (i64, i64)>) -> (i64, i64) {
    dl_sizes
        .values()
        .fold((0, 0), |(d, t), (a, b)| (d.saturating_add(*a), t.saturating_add(*b)))
}

fn apply_download_end(
    dl_sizes: &mut HashMap<String, (i64, i64)>,
    download_id: &str,
    transfer_status: u32,
) {
    if transfer_status != 2
        && let Some((dl, tot)) = dl_sizes.get_mut(download_id)
        && *tot > 0
    {
        *dl = *tot;
    }
}

fn deduplicate_packages(pkgs: Vec<Package>) -> Vec<Package> {
    let mut by_key: HashMap<(String, String), Package> = HashMap::new();
    for pkg in pkgs {
        let key = (pkg.name.clone(), pkg.arch.clone());
        match by_key.get(&key) {
            Some(existing) if existing.is_installed && !pkg.is_installed => {}
            _ => {
                by_key.insert(key, pkg);
            }
        }
    }
    by_key.into_values().collect()
}

fn filter_and_rank_search(pkgs: &[Package], query: &str, include_low_level: bool) -> Vec<Package> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut results: Vec<Package> = pkgs
        .iter()
        .filter(|p| {
            matches_search_query(p, trimmed)
                && should_include_in_search(p, trimmed, include_low_level)
        })
        .cloned()
        .collect();
    results.sort_by_key(|p| search_rank(p, trimmed));
    results.truncate(SEARCH_RESULT_LIMIT);
    results
}

fn enqueue_coalesced(deferred: &mut VecDeque<AppCommand>, cmd: AppCommand) {
    match &cmd {
        AppCommand::Search { .. } => {
            deferred.retain(|c| !matches!(c, AppCommand::Search { .. }));
            deferred.push_front(cmd);
        }
        AppCommand::FetchPackageDetails { .. } => {
            deferred.retain(|c| !matches!(c, AppCommand::FetchPackageDetails { .. }));
            deferred.push_front(cmd);
        }
        AppCommand::LoadUpdates => {
            deferred.retain(|c| !matches!(c, AppCommand::LoadUpdates));
            deferred.push_back(cmd);
        }
        AppCommand::LoadInstalled => {
            deferred.retain(|c| !matches!(c, AppCommand::LoadInstalled));
            deferred.push_back(cmd);
        }
        AppCommand::LoadRepos => {
            deferred.retain(|c| !matches!(c, AppCommand::LoadRepos));
            deferred.push_back(cmd);
        }
        _ => deferred.push_back(cmd),
    }
}

fn is_session_error(err: &anyhow::Error) -> bool {
    let msg = format!("{err:#}");
    if msg.contains("open_session failed") {
        return false;
    }
    [
        "UnknownObject",
        "UnknownInterface",
        "ServiceUnknown",
        "SessionNotFound",
        "NameHasNoOwner",
        "ConnectionClosed",
        "/org/rpm/dnf/v0/session_",
    ]
    .iter()
    .any(|needle| msg.contains(needle))
}

fn merge_package_details(
    installed: Option<Package>,
    upgrade: Option<Package>,
    prefer_installed: bool,
) -> Option<Package> {
    match (installed, upgrade) {
        (Some(mut inst), Some(up)) => {
            if prefer_installed {
                if inst.download_size == 0 {
                    inst.download_size = up.download_size;
                }
                if inst.summary.is_empty() {
                    inst.summary = up.summary;
                }
                if inst.description.is_empty() {
                    inst.description = up.description;
                }
                if inst.url.is_empty() {
                    inst.url = up.url;
                }
                if inst.license.is_empty() {
                    inst.license = up.license;
                }
                if inst.requires.is_empty() {
                    inst.requires = up.requires;
                }
                if inst.files.is_empty() {
                    inst.files = up.files;
                }
                Some(inst)
            } else {
                let mut merged = up;
                merged.is_installed = true;
                if merged.from_repo_id.is_empty() {
                    merged.from_repo_id = inst.from_repo_id;
                }
                if merged.reason.is_empty() {
                    merged.reason = inst.reason;
                }
                if merged.install_size == 0 {
                    merged.install_size = inst.install_size;
                }
                Some(merged)
            }
        }
        (Some(inst), None) => Some(inst),
        (None, Some(mut up)) => {
            // Entries returned from `scope = "upgrades"` always correspond to installed RPMs.
            up.is_installed = true;
            Some(up)
        }
        (None, None) => None,
    }
}

fn parse_transaction_item(item: RawTransactionItem) -> Option<TransactionItemPreview> {
    let (_obj_type, action, reason, _tx_attrs, obj) = item;
    let name = get_string(&obj, "name").or_else(|| get_string(&obj, "groupid"))?;
    Some(TransactionItemPreview {
        name,
        evr: get_string(&obj, "evr").unwrap_or_default(),
        arch: get_string(&obj, "arch").unwrap_or_default(),
        repo_id: get_string(&obj, "repo_id").unwrap_or_default(),
        action,
        reason,
        install_size: get_u64(&obj, "install_size").unwrap_or(0),
        download_size: get_u64(&obj, "package_size")
            .or_else(|| get_u64(&obj, "download_size"))
            .unwrap_or(0),
    })
}

fn get_string(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(|v| String::try_from(v.clone()).ok())
}

fn get_bool(map: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    map.get(key)
        .and_then(|v| bool::try_from(v.clone()).ok())
}

fn get_u64(map: &HashMap<String, OwnedValue>, key: &str) -> Option<u64> {
    let v = map.get(key)?;
    u64::try_from(v.clone())
        .ok()
        .or_else(|| i64::try_from(v.clone()).ok().map(|n| n.max(0) as u64))
}

fn format_download_status(label: &str, sum_dl: i64, sum_tot: i64, speed_bps: Option<u64>) -> String {
    let dl = sum_dl.max(0) as u64;
    if sum_tot > 0 {
        let tot = sum_tot as u64;
        let pct = (dl as f64 / tot as f64).clamp(0.0, 1.0) * 100.0;
        if let Some(bps) = speed_bps.filter(|&b| b > 0) {
            format!(
                "Downloading {label} · {} / {} ({pct:.0}% · {}/s)",
                format_bytes(dl),
                format_bytes(tot),
                format_bytes(bps),
            )
        } else {
            format!(
                "Downloading {label} · {} / {} ({pct:.0}%)",
                format_bytes(dl),
                format_bytes(tot),
            )
        }
    } else if dl > 0 {
        if let Some(bps) = speed_bps.filter(|&b| b > 0) {
            format!(
                "Downloading {label} · {} ({}/s)",
                format_bytes(dl),
                format_bytes(bps),
            )
        } else {
            format!("Downloading {label} · {}", format_bytes(dl))
        }
    } else {
        format!("Downloading {label}")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_download_end, deduplicate_packages, enqueue_coalesced, filter_and_rank_search,
        format_download_status, is_session_error, merge_package_details, parse_transaction_item,
        sum_download_sizes,
    };
    use crate::model::{AppCommand, Package};
    use anyhow::anyhow;
    use std::collections::{HashMap, VecDeque};
    use zbus::zvariant::OwnedValue;

    #[test]
    fn detects_session_errors_without_false_positives() {
        assert!(is_session_error(&anyhow!(
            "org.freedesktop.DBus.Error.UnknownObject: /org/rpm/dnf/v0/session_1"
        )));
        assert!(is_session_error(&anyhow!("SessionNotFound")));
        assert!(!is_session_error(&anyhow!(
            "SessionManager.open_session failed"
        )));
        assert!(!is_session_error(&anyhow!(
            "org.freedesktop.DBus.Error.NoReply: timed out"
        )));
    }

    #[test]
    fn parses_transaction_item_from_dbus_map() {
        use zbus::zvariant::Value;
        let mut obj: HashMap<String, OwnedValue> = HashMap::new();
        obj.insert("name".into(), Value::from("btop").try_to_owned().unwrap());
        obj.insert("evr".into(), Value::from("1.4.0-1.fc43").try_to_owned().unwrap());
        obj.insert("arch".into(), Value::from("x86_64").try_to_owned().unwrap());
        obj.insert("repo_id".into(), Value::from("fedora").try_to_owned().unwrap());
        obj.insert("install_size".into(), OwnedValue::from(4096_u64));
        obj.insert("package_size".into(), OwnedValue::from(1024_u64));

        let raw = (
            "Package".to_string(),
            "Install".to_string(),
            "User".to_string(),
            HashMap::new(),
            obj,
        );
        let parsed = parse_transaction_item(raw).expect("valid item");
        assert_eq!(parsed.name, "btop");
        assert_eq!(parsed.arch, "x86_64");
        assert_eq!(parsed.action, "Install");
        assert_eq!(parsed.install_size, 4096);
        assert_eq!(parsed.download_size, 1024);
    }

    #[test]
    fn coalesces_and_prioritizes_deferred_commands() {
        let mut q = VecDeque::new();
        enqueue_coalesced(&mut q, AppCommand::LoadInstalled);
        enqueue_coalesced(&mut q, AppCommand::LoadUpdates);
        enqueue_coalesced(
            &mut q,
            AppCommand::Search {
                query: "ri".into(),
                include_low_level: false,
            },
        );
        enqueue_coalesced(
            &mut q,
            AppCommand::Search {
                query: "ripgrep".into(),
                include_low_level: true,
            },
        );
        enqueue_coalesced(&mut q, AppCommand::LoadInstalled);

        assert_eq!(q.len(), 3);
        assert!(matches!(
            q.pop_front(),
            Some(AppCommand::Search { ref query, include_low_level: true }) if query == "ripgrep"
        ));
        assert!(matches!(q.pop_front(), Some(AppCommand::LoadUpdates)));
        assert!(matches!(q.pop_front(), Some(AppCommand::LoadInstalled)));
    }

    #[test]
    fn merge_package_details_preserves_installed_state_for_updatable_packages() {
        let base_pkg = |is_installed: bool, version: &str| Package {
            name: "btop".into(),
            epoch: "0".into(),
            version: version.into(),
            release: "1.fc43".into(),
            arch: "x86_64".into(),
            evr: format!("{version}-1.fc43"),
            nevra: format!("btop-{version}-1.fc43.x86_64"),
            full_nevra: format!("btop-0:{version}-1.fc43.x86_64"),
            repo_id: if is_installed { "@System" } else { "updates" }.into(),
            from_repo_id: if is_installed { "fedora" } else { "" }.into(),
            is_installed,
            install_size: 2048,
            download_size: if is_installed { 0 } else { 1024 },
            summary: "Resource monitor".into(),
            description: String::new(),
            url: String::new(),
            license: "Apache-2.0".into(),
            reason: if is_installed { "user" } else { "" }.into(),
            vendor: String::new(),
            group: String::new(),
            requires: vec![],
            provides: vec![],
            files: vec![],
        };

        // Opening from Updates tab (`prefer_installed = false`) retains `is_installed` & reason.
        let from_updates = merge_package_details(
            Some(base_pkg(true, "1.3.0")),
            Some(base_pkg(false, "1.4.0")),
            false,
        )
        .expect("merged update details");
        assert!(from_updates.is_installed);
        assert_eq!(from_updates.reason, "user");
        assert_eq!(from_updates.from_repo_id, "fedora");
        assert_eq!(from_updates.download_size, 1024);

        // Even if installed query missed, an upgrade candidate is still installed on the system.
        let upgrade_only = merge_package_details(None, Some(base_pkg(false, "1.4.0")), false)
            .expect("upgrade candidate");
        assert!(upgrade_only.is_installed);

        // Opening from Installed/Search (`prefer_installed = true`) retains installed info & adds download_size.
        let from_installed = merge_package_details(
            Some(base_pkg(true, "1.3.0")),
            Some(base_pkg(false, "1.4.0")),
            true,
        )
        .expect("merged installed details");
        assert!(from_installed.is_installed);
        assert_eq!(from_installed.version, "1.3.0");
        assert_eq!(from_installed.download_size, 1024);
        assert_eq!(from_installed.reason, "user");
    }

    #[test]
    fn formats_download_status_with_and_without_speed() {
        assert_eq!(
            format_download_status("wine", 512 * 1024, 1024 * 1024, Some(2 * 1024 * 1024)),
            "Downloading wine · 512 KB / 1.0 MB (50% · 2.0 MB/s)"
        );
        assert_eq!(
            format_download_status("wine", 512 * 1024, 1024 * 1024, None),
            "Downloading wine · 512 KB / 1.0 MB (50%)"
        );
        assert_eq!(
            format_download_status("wine", 1024 * 1024, 0, Some(512 * 1024)),
            "Downloading wine · 1.0 MB (512 KB/s)"
        );
        assert_eq!(
            format_download_status("wine", 0, 0, None),
            "Downloading wine"
        );
    }

    #[test]
    fn download_totals_preserve_progress_and_do_not_complete_failed_items() {
        let mut sizes = HashMap::new();
        sizes.insert("pkg-a".to_string(), (500, 1000));
        sizes.insert("pkg-b".to_string(), (0, 1000));
        assert_eq!(sum_download_sizes(&sizes), (500, 2000));

        // Failed download (transfer_status == 2) must not jump to 100%.
        apply_download_end(&mut sizes, "pkg-b", 2);
        assert_eq!(sizes.get("pkg-b"), Some(&(0, 1000)));
        assert_eq!(sum_download_sizes(&sizes), (500, 2000));

        // Completed download (transfer_status == 0) fills to total.
        apply_download_end(&mut sizes, "pkg-a", 0);
        assert_eq!(sizes.get("pkg-a"), Some(&(1000, 1000)));
        assert_eq!(sum_download_sizes(&sizes), (1000, 2000));
    }

    #[test]
    fn deduplicates_and_filters_search_catalog_by_summary_and_tokens() {
        let make_pkg = |name: &str, arch: &str, summary: &str, installed: bool| Package {
            name: name.into(),
            epoch: String::new(),
            version: "1.0.0".into(),
            release: "1.fc44".into(),
            arch: arch.into(),
            evr: "1.0.0-1.fc44".into(),
            nevra: format!("{name}-1.0.0-1.fc44.{arch}"),
            full_nevra: format!("{name}-0:1.0.0-1.fc44.{arch}"),
            repo_id: if installed { "@System" } else { "fedora" }.into(),
            from_repo_id: String::new(),
            is_installed: installed,
            install_size: 1024,
            download_size: 512,
            summary: summary.into(),
            description: String::new(),
            url: String::new(),
            license: "MIT".into(),
            reason: if installed { "user" } else { "" }.into(),
            vendor: String::new(),
            group: String::new(),
            requires: vec![],
            provides: vec![],
            files: vec![],
        };

        let deduped = deduplicate_packages(vec![
            make_pkg("firefox", "x86_64", "Fast Web Browser", false),
            make_pkg("firefox", "x86_64", "Fast Web Browser", true),
            make_pkg("gtk4-devel", "x86_64", "Development files for web apps", false),
            make_pkg("gnome-terminal", "x86_64", "Terminal emulator for GNOME", false),
        ]);
        assert_eq!(deduped.len(), 3);
        let ff = deduped.iter().find(|p| p.name == "firefox").unwrap();
        assert!(ff.is_installed);

        let browser_hits = filter_and_rank_search(&deduped, "web browser", false);
        assert_eq!(browser_hits.len(), 1);
        assert_eq!(browser_hits[0].name, "firefox");

        let term_hits = filter_and_rank_search(&deduped, "gnome terminal", false);
        assert_eq!(term_hits.len(), 1);
        assert_eq!(term_hits[0].name, "gnome-terminal");

        let low_level_hidden = filter_and_rank_search(&deduped, "web", false);
        assert_eq!(low_level_hidden.len(), 1);
        let low_level_shown = filter_and_rank_search(&deduped, "web", true);
        assert_eq!(low_level_shown.len(), 2);
    }
}
