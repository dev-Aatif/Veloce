pub mod detail_page;
pub mod package_row;
pub mod transaction_dialog;

use crate::model::{
    AppCommand, AppEvent, AppSettings, NotifyInterval, Package, PendingQueue, QueueAction, RepoInfo,
    SEARCH_RESULT_LIMIT, contains_ascii_icase, format_fingerprint, humanize_error,
    is_valid_copr_slug, package_spec, pluralize,
};
use adw::gtk;
use adw::prelude::*;
use async_channel::{Receiver, Sender};
use detail_page::{DetailPageHandle, DetailViewState};
use package_row::{
    PackageRowEntry, PackageRowObject, create_package_list_view, focus_package_list_view,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;
use transaction_dialog::TransactionDialogAction;

type RefreshCallback = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

struct KeyImportPrompt {
    key_id: String,
    user_ids: Vec<String>,
    fingerprint: String,
    url: String,
}

#[derive(Default)]
struct UiState {
    settings: AppSettings,
    queue_mode: bool,
    queue: PendingQueue,
    include_low_level_search: bool,
    user_installed_only: bool,
    updates_main_only: bool,
    default_allow_erasing: bool,
    transaction_in_progress: bool,
    transaction_uncancellable: bool,
    prepare_in_progress: bool,
    last_prepared_from_queue: bool,
    repos_loaded_once: bool,
    repo_toggle_in_flight: bool,
    compact_rows: bool,
    updates_loaded: bool,
    installed_loaded: bool,
    search_pending: bool,
    last_prepared_request: Option<(Vec<String>, Vec<String>, Vec<String>)>,
    search_results: Vec<Package>,
    updates: Vec<Package>,
    installed: Vec<Package>,
    repos: Vec<RepoInfo>,
    updates_filter: String,
    installed_filter: String,
    search_debounce: Option<gtk::glib::SourceId>,
    updates_debounce: Option<gtk::glib::SourceId>,
    installed_debounce: Option<gtk::glib::SourceId>,
    active_detail_pkg: Option<String>,
    active_detail_arch: Option<String>,
    active_detail_base: Option<Package>,
    active_detail_loading: bool,
    active_detail_handle: Option<DetailPageHandle>,
    active_key_dialog: Option<adw::AlertDialog>,
    pending_key_prompts: VecDeque<KeyImportPrompt>,
}

impl UiState {
    fn actions_enabled(&self) -> bool {
        !self.transaction_in_progress && !self.prepare_in_progress
    }
}

pub fn build_window(
    app: &adw::Application,
    cmd_tx: Sender<AppCommand>,
    evt_rx: Receiver<AppEvent>,
) {
    let loaded_settings = AppSettings::load();
    let state = Rc::new(RefCell::new(UiState {
        queue_mode: loaded_settings.queue_mode,
        include_low_level_search: loaded_settings.include_low_level_search,
        user_installed_only: loaded_settings.user_installed_only,
        updates_main_only: loaded_settings.updates_main_only,
        default_allow_erasing: loaded_settings.default_allow_erasing,
        settings: loaded_settings.clone(),
        ..Default::default()
    }));

    let stack = adw::ViewStack::builder().build();

    // --- 1. Search Page ---
    let search_entry = gtk::SearchEntry::builder()
        .placeholder_text("Search Fedora RPMs (e.g. ripgrep, btop, neovim)…")
        .hexpand(true)
        .build();
    let all_rpms_switch = gtk::Switch::builder()
        .active(loaded_settings.include_low_level_search)
        .valign(gtk::Align::Center)
        .tooltip_text("Include -devel, libraries, and debug packages")
        .build();
    let all_rpms_label = gtk::Label::builder()
        .label("All RPMs")
        .css_classes(["caption"])
        .build();
    all_rpms_switch.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        all_rpms_label.upcast_ref()
    ])]);
    let search_bar_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .build();
    search_bar_box.append(&search_entry);
    search_bar_box.append(&all_rpms_label);
    search_bar_box.append(&all_rpms_switch);
    let search_count_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["caption", "dim-label", "numeric"])
        .visible(false)
        .build();
    let search_top_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    search_top_box.append(&search_bar_box);
    search_top_box.append(&search_count_label);

    let search_store = gtk::gio::ListStore::new::<PackageRowObject>();
    let search_status = adw::StatusPage::builder()
        .icon_name("system-search-symbolic")
        .title("Search RPM Packages")
        .description("Type at least 2 characters to search enabled repositories.")
        .vexpand(true)
        .build();

    // --- 2. Updates Page ---
    let queue_toggle = gtk::ToggleButton::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("view-list-symbolic")
                .label("Queue")
                .build(),
        )
        .active(loaded_settings.queue_mode)
        .tooltip_text("Queue Mode (Ctrl+Shift+Q): batch multiple installs, updates, and removals")
        .build();
    queue_toggle.update_property(&[gtk::accessible::Property::Label(
        "Queue Mode (Ctrl+Shift+Q): batch multiple installs, updates, and removals",
    )]);
    let update_all_btn = gtk::Button::builder()
        .label("Update All")
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let refresh_btn = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Refresh repository metadata (F5)")
        .build();
    refresh_btn.update_property(&[gtk::accessible::Property::Label("Refresh repository metadata")]);
    let updates_toolbar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .build();
    let updates_heading = gtk::Label::builder()
        .label("Available System Updates")
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["title-4"])
        .build();
    updates_toolbar.append(&updates_heading);
    updates_toolbar.append(&queue_toggle);
    updates_toolbar.append(&refresh_btn);
    updates_toolbar.append(&update_all_btn);

    let updates_filter_entry = gtk::SearchEntry::builder()
        .placeholder_text("Filter available updates…")
        .hexpand(true)
        .build();
    let queue_visible_btn = gtk::Button::builder()
        .label("Queue Visible")
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .visible(false)
        .tooltip_text("Queue or unqueue all visible updates (Ctrl+Shift+A)")
        .build();
    let updates_main_only_switch = gtk::Switch::builder()
        .active(loaded_settings.updates_main_only)
        .valign(gtk::Align::Center)
        .tooltip_text(
            "Show main packages only — updating them automatically pulls in related sub-packages and dependencies",
        )
        .build();
    let updates_main_only_label = gtk::Label::builder()
        .label("Main packages")
        .css_classes(["caption"])
        .build();
    updates_main_only_switch.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        updates_main_only_label.upcast_ref()
    ])]);
    let updates_filter_controls = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk::Align::End)
        .build();
    updates_filter_controls.append(&queue_visible_btn);
    updates_filter_controls.append(&updates_main_only_label);
    updates_filter_controls.append(&updates_main_only_switch);
    let updates_filter_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .visible(false)
        .build();
    updates_filter_bar.append(&updates_filter_entry);
    updates_filter_bar.append(&updates_filter_controls);
    let updates_count_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["caption", "dim-label", "numeric"])
        .visible(false)
        .build();
    let updates_top_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    updates_top_box.append(&updates_toolbar);
    updates_top_box.append(&updates_filter_bar);
    updates_top_box.append(&updates_count_label);

    let updates_store = gtk::gio::ListStore::new::<PackageRowObject>();
    let updates_status = adw::StatusPage::builder()
        .icon_name("software-update-available-symbolic")
        .title("Checking for Updates…")
        .description("Querying enabled repositories via DNF5.")
        .vexpand(true)
        .build();

    // --- 3. Installed Page ---
    let installed_filter_entry = gtk::SearchEntry::builder()
        .placeholder_text("Filter installed packages…")
        .hexpand(true)
        .build();
    let user_only_switch = gtk::Switch::builder()
        .active(loaded_settings.user_installed_only)
        .valign(gtk::Align::Center)
        .tooltip_text("Hide automatically pulled dependencies")
        .build();
    let user_only_label = gtk::Label::builder()
        .label("User-installed")
        .css_classes(["caption"])
        .build();
    user_only_switch.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        user_only_label.upcast_ref()
    ])]);
    let installed_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .build();
    installed_bar.append(&installed_filter_entry);
    installed_bar.append(&user_only_label);
    installed_bar.append(&user_only_switch);
    let installed_count_label = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["caption", "dim-label", "numeric"])
        .visible(false)
        .build();
    let installed_top_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    installed_top_box.append(&installed_bar);
    installed_top_box.append(&installed_count_label);

    let installed_store = gtk::gio::ListStore::new::<PackageRowObject>();
    let installed_status = adw::StatusPage::builder()
        .icon_name("application-x-executable-symbolic")
        .title("Loading Installed Packages…")
        .description("Reading installed RPMs from the system database.")
        .vexpand(true)
        .build();

    // --- 4. Repos Page ---
    let copr_group = adw::PreferencesGroup::builder()
        .title("COPR Repositories")
        .description("Add a Fedora COPR repository using owner/project syntax.")
        .build();
    let copr_entry = adw::EntryRow::builder()
        .title("Enable COPR (owner/project)")
        .show_apply_button(true)
        .build();
    copr_group.add(&copr_entry);

    let repos_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let repos_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(18)
        .margin_bottom(24)
        .margin_start(18)
        .margin_end(18)
        .build();
    repos_box.append(&copr_group);
    repos_box.append(&repos_list);
    let repos_clamp = adw::Clamp::builder()
        .maximum_size(760)
        .child(&repos_box)
        .build();
    let repos_scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&repos_clamp)
        .build();

    // --- HeaderBar, Busy Spinner + Label, Menu, Disconnected Banner, Queue & Progress bars ---
    let busy_spinner = gtk::Spinner::builder()
        .spinning(false)
        .visible(false)
        .valign(gtk::Align::Center)
        .tooltip_text("Querying DNF5 daemon…")
        .build();
    let busy_label = gtk::Label::builder()
        .css_classes(["caption", "dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(24)
        .visible(false)
        .valign(gtk::Align::Center)
        .build();
    let busy_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .valign(gtk::Align::Center)
        .build();
    busy_box.append(&busy_spinner);
    busy_box.append(&busy_label);

    let primary_menu = gtk::gio::Menu::new();
    primary_menu.append(Some("Refresh Metadata"), Some("win.refresh"));
    primary_menu.append(Some("Preferences"), Some("win.preferences"));
    primary_menu.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    primary_menu.append(Some("About Veloce"), Some("win.about"));
    let menu_btn = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&primary_menu)
        .tooltip_text("Main Menu")
        .build();
    menu_btn.update_property(&[gtk::accessible::Property::Label("Main Menu")]);

    let view_switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    let header_bar = adw::HeaderBar::builder()
        .title_widget(&view_switcher)
        .build();
    header_bar.pack_start(&busy_box);
    header_bar.pack_end(&menu_btn);

    let disconnected_banner = adw::Banner::builder()
        .title("Could not connect to dnf5daemon-server")
        .button_label("Reconnect")
        .use_markup(false)
        .revealed(false)
        .build();

    let view_switcher_bar = adw::ViewSwitcherBar::builder()
        .stack(&stack)
        .build();

    // Queue banner with inspectable popover
    let queue_popover_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let queue_popover_scroll = gtk::ScrolledWindow::builder()
        .min_content_width(280)
        .max_content_height(260)
        .propagate_natural_height(true)
        .child(&queue_popover_list)
        .build();
    let queue_popover = gtk::Popover::builder()
        .child(&queue_popover_scroll)
        .build();
    let queue_summary_btn = gtk::MenuButton::builder()
        .label("0 queued changes")
        .popover(&queue_popover)
        .css_classes(["flat"])
        .halign(gtk::Align::Start)
        .hexpand(true)
        .tooltip_text("Inspect or remove queued changes")
        .build();
    let queue_clear_btn = gtk::Button::builder().label("Clear").build();
    let queue_apply_btn = gtk::Button::builder()
        .label("Review & Apply")
        .css_classes(["suggested-action"])
        .tooltip_text("Review & apply queued changes (Ctrl+Enter)")
        .build();
    let queue_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    queue_box.append(&queue_summary_btn);
    queue_box.append(&queue_clear_btn);
    queue_box.append(&queue_apply_btn);
    let queue_revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideUp)
        .child(&queue_box)
        .build();

    // Progress banner
    let progress_label = gtk::Label::builder()
        .label("Working…")
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let progress_bar = gtk::ProgressBar::builder().hexpand(true).build();
    let progress_cancel_btn = gtk::Button::builder().label("Cancel").build();
    let progress_col = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .build();
    progress_col.append(&progress_label);
    progress_col.append(&progress_bar);
    let progress_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    progress_row.append(&progress_col);
    progress_row.append(&progress_cancel_btn);
    let progress_revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideUp)
        .child(&progress_row)
        .build();

    let toast_overlay = adw::ToastOverlay::new();

    let send_cmd = {
        let cmd_tx = cmd_tx.clone();
        let toast_overlay = toast_overlay.clone();
        move |cmd: AppCommand| -> bool {
            if let Err(err) = cmd_tx.try_send(cmd) {
                tracing::warn!(?err, "backend command channel saturated");
                show_toast(&toast_overlay, "Backend is busy; please try again");
                false
            } else {
                true
            }
        }
    };

    {
        let send = send_cmd.clone();
        disconnected_banner.connect_button_clicked(move |_| {
            send(AppCommand::Reconnect);
        });
    }

    let refresh_slot: RefreshCallback = Rc::new(RefCell::new(None));

    let sync_tx_controls: Rc<dyn Fn()> = {
        let state = state.clone();
        let update_all_btn = update_all_btn.clone();
        let queue_visible_btn = queue_visible_btn.clone();
        let queue_clear_btn = queue_clear_btn.clone();
        let queue_apply_btn = queue_apply_btn.clone();
        let queue_summary_btn = queue_summary_btn.clone();
        let queue_popover = queue_popover.clone();
        let queue_popover_list = queue_popover_list.clone();
        let progress_cancel_btn = progress_cancel_btn.clone();
        let repos_list = repos_list.clone();
        let copr_entry = copr_entry.clone();
        Rc::new(move || {
            let st = state.borrow();
            let busy = !st.actions_enabled();
            let has_updates = !st.updates.is_empty();
            update_all_btn.set_sensitive(has_updates && !busy);
            queue_visible_btn.set_sensitive(!busy);
            queue_clear_btn.set_sensitive(!busy);
            queue_apply_btn.set_sensitive(!busy);
            queue_summary_btn.set_sensitive(!busy);
            queue_popover_list.set_sensitive(!busy);
            if busy {
                queue_popover.popdown();
            }
            repos_list.set_sensitive(!busy);
            copr_entry.set_sensitive(!busy);
            if st.transaction_in_progress && !st.transaction_uncancellable {
                progress_cancel_btn.set_sensitive(true);
                progress_cancel_btn.set_tooltip_text(Some("Cancel download"));
            } else {
                progress_cancel_btn.set_sensitive(false);
            }
        })
    };

    let sync_queue_banner: Rc<dyn Fn()> = {
        let state = state.clone();
        let queue_revealer = queue_revealer.clone();
        let queue_summary_btn = queue_summary_btn.clone();
        let queue_toggle = queue_toggle.clone();
        let queue_popover_list = queue_popover_list.clone();
        let refresh_slot = refresh_slot.clone();
        Rc::new(move || {
            let (queue_mode, is_empty, entries) = {
                let st = state.borrow();
                (st.queue_mode, st.queue.is_empty(), st.queue.entries())
            };
            let count = entries.len();
            queue_summary_btn.set_label(&format!("{} queued", pluralize(count, "change", "changes")));
            queue_revealer.set_reveal_child(queue_mode && !is_empty);
            if !is_empty {
                queue_toggle.set_tooltip_text(Some(&format!(
                    "Queue Mode ({} staged)",
                    pluralize(count, "change", "changes")
                )));
            } else {
                queue_toggle.set_tooltip_text(Some(
                    "Queue Mode (Ctrl+Shift+Q): batch multiple installs, updates, and removals",
                ));
            }

            clear_listbox(&queue_popover_list);
            for (name, arch, action) in entries {
                let title = package_spec(&name, &arch);
                let row = adw::ActionRow::builder()
                    .title(gtk::glib::markup_escape_text(&title))
                    .subtitle(action.label())
                    .build();
                let rm_btn = gtk::Button::builder()
                    .icon_name("window-close-symbolic")
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .tooltip_text("Remove from queue")
                    .build();
                let st_rm = state.clone();
                let summary_btn = queue_summary_btn.clone();
                let rev = queue_revealer.clone();
                let toggle = queue_toggle.clone();
                let pop = queue_popover.clone();
                let pop_list = queue_popover_list.clone();
                let r_slot = refresh_slot.clone();
                let row_ref = row.clone();
                rm_btn.connect_clicked(move |_| {
                    if !st_rm.borrow().actions_enabled() {
                        return;
                    }
                    st_rm.borrow_mut().queue.remove(&name, &arch);
                    pop_list.remove(&row_ref);
                    let (qm, rem, rem_empty) = {
                        let st = st_rm.borrow();
                        (st.queue_mode, st.queue.len(), st.queue.is_empty())
                    };
                    summary_btn.set_label(&format!("{} queued", pluralize(rem, "change", "changes")));
                    if rem_empty {
                        pop.popdown();
                        toggle.set_tooltip_text(Some(
                            "Queue Mode (Ctrl+Shift+Q): batch multiple installs, updates, and removals",
                        ));
                    } else {
                        toggle.set_tooltip_text(Some(&format!(
                            "Queue Mode ({} staged)",
                            pluralize(rem, "change", "changes")
                        )));
                    }
                    rev.set_reveal_child(qm && !rem_empty);
                    if let Some(cb) = r_slot.borrow().as_ref() {
                        cb();
                    }
                });
                row.add_suffix(&rm_btn);
                queue_popover_list.append(&row);
            }
        })
    };

    let handle_pkg_action: Rc<dyn Fn(Package, QueueAction)> = {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let sync_queue_banner = sync_queue_banner.clone();
        let sync_controls = sync_tx_controls.clone();
        let toast_overlay = toast_overlay.clone();
        let refresh_slot = refresh_slot.clone();
        Rc::new(move |pkg: Package, action: QueueAction| {
            let (enabled, queue_mode) = {
                let st = state.borrow();
                (st.actions_enabled(), st.queue_mode)
            };
            if !enabled {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            if queue_mode {
                let added = state.borrow_mut().queue.toggle(&pkg.name, &pkg.arch, action);
                let spec = package_spec(&pkg.name, &pkg.arch);
                let msg = if added {
                    format!("Queued {} for {spec}", action.label())
                } else {
                    format!("Removed {spec} from queue")
                };
                show_toast(&toast_overlay, &msg);
                sync_queue_banner();
                if let Some(cb) = refresh_slot.borrow().as_ref() {
                    cb();
                }
            } else {
                let spec = package_spec(&pkg.name, &pkg.arch);
                let (install, remove, upgrade) = match action {
                    QueueAction::Install => (vec![spec], vec![], vec![]),
                    QueueAction::Remove => (vec![], vec![spec], vec![]),
                    QueueAction::Upgrade => (vec![], vec![], vec![spec]),
                };
                let allow_erasing = {
                    let mut st = state.borrow_mut();
                    st.prepare_in_progress = true;
                    st.last_prepared_from_queue = false;
                    st.last_prepared_request =
                        Some((install.clone(), remove.clone(), upgrade.clone()));
                    st.default_allow_erasing
                };
                sync_controls();
                if let Some(cb) = refresh_slot.borrow().as_ref() {
                    cb();
                }
                if !send_cmd(AppCommand::PrepareTransaction {
                    install,
                    remove,
                    upgrade,
                    allow_erasing,
                }) {
                    state.borrow_mut().prepare_in_progress = false;
                    sync_controls();
                    if let Some(cb) = refresh_slot.borrow().as_ref() {
                        cb();
                    }
                }
            }
        })
    };

    let nav_view = adw::NavigationView::new();

    let open_detail_page: Rc<dyn Fn(Package)> = {
        let state = state.clone();
        let nav_view = nav_view.clone();
        let send_cmd = send_cmd.clone();
        let handle_pkg_action = handle_pkg_action.clone();
        Rc::new(move |pkg: Package| {
            if nav_view
                .visible_page()
                .and_then(|p| p.tag())
                .as_deref()
                == Some("detail")
            {
                return;
            }
            let (initial_pkg, view, updates_only) = {
                let mut st = state.borrow_mut();
                let initial_pkg = enrich_initial_detail_pkg(&st, &pkg);
                let view = detail_view_state(&st, &initial_pkg, true);
                let updates_only = !pkg.is_installed && view.has_update;
                st.active_detail_pkg = Some(pkg.name.clone());
                st.active_detail_arch = Some(pkg.arch.clone());
                st.active_detail_base = Some(initial_pkg.clone());
                st.active_detail_loading = true;
                (initial_pkg, view, updates_only)
            };
            let handle = DetailPageHandle::build(&initial_pkg, &view, &handle_pkg_action);
            state.borrow_mut().active_detail_handle = Some(handle.clone());
            nav_view.push(&handle.page);
            if !send_cmd(AppCommand::FetchPackageDetails {
                name: pkg.name,
                arch: pkg.arch,
                updates_only,
                prefer_installed: initial_pkg.is_installed,
            }) {
                let mut st = state.borrow_mut();
                st.active_detail_loading = false;
                if let Some(base) = st.active_detail_base.clone() {
                    let v = detail_view_state(&st, &base, false);
                    handle.update(&base, &v, &handle_pkg_action);
                }
            }
        })
    };

    // Build virtualized ListViews for Search, Updates, and Installed
    let search_list_view = create_package_list_view(
        &search_store,
        {
            let open = open_detail_page.clone();
            move |p| open(p)
        },
        {
            let act = handle_pkg_action.clone();
            move |p, a| act(p, a)
        },
    );
    let (search_scroll_wrap, search_list_scroll) =
        virtual_list_container(&search_top_box, &search_list_view, &search_status);
    let search_page = stack.add_titled(&search_scroll_wrap, Some("search"), "Search");
    search_page.set_icon_name(Some("system-search-symbolic"));

    let updates_list_view = create_package_list_view(
        &updates_store,
        {
            let open = open_detail_page.clone();
            move |p| open(p)
        },
        {
            let act = handle_pkg_action.clone();
            move |p, a| act(p, a)
        },
    );
    let (updates_scroll_wrap, updates_list_scroll) =
        virtual_list_container(&updates_top_box, &updates_list_view, &updates_status);
    let updates_page = stack.add_titled(&updates_scroll_wrap, Some("updates"), "Updates");
    updates_page.set_icon_name(Some("software-update-available-symbolic"));

    let installed_list_view = create_package_list_view(
        &installed_store,
        {
            let open = open_detail_page.clone();
            move |p| open(p)
        },
        {
            let act = handle_pkg_action.clone();
            move |p, a| act(p, a)
        },
    );
    let (installed_scroll_wrap, installed_list_scroll) =
        virtual_list_container(&installed_top_box, &installed_list_view, &installed_status);
    let installed_page = stack.add_titled(&installed_scroll_wrap, Some("installed"), "Installed");
    installed_page.set_icon_name(Some("application-x-executable-symbolic"));

    let repos_page = stack.add_titled(&repos_scroll, Some("repos"), "Repos");
    repos_page.set_icon_name(Some("folder-remote-symbolic"));

    let bottom_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    bottom_box.append(&progress_revealer);
    bottom_box.append(&queue_revealer);
    bottom_box.append(&view_switcher_bar);

    let root_toolbar = adw::ToolbarView::new();
    root_toolbar.add_top_bar(&header_bar);
    root_toolbar.add_top_bar(&disconnected_banner);
    root_toolbar.set_content(Some(&stack));
    root_toolbar.add_bottom_bar(&bottom_box);

    let root_nav_page = adw::NavigationPage::builder()
        .title("Veloce")
        .tag("home")
        .child(&root_toolbar)
        .build();

    nav_view.add(&root_nav_page);
    toast_overlay.set_child(Some(&nav_view));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Veloce")
        .icon_name("io.github.veloce.App")
        .default_width(820)
        .default_height(640)
        .width_request(360)
        .content(&toast_overlay)
        .build();

    // Ensure bundled icon is discoverable in both `cargo run` and standalone/GH-release installs
    register_app_icon(&window);

    // Window actions (Refresh, Preferences, About)
    {
        let st_ref = state.clone();
        let send_ref = send_cmd.clone();
        let toast_ref = toast_overlay.clone();
        let act_refresh = gtk::gio::SimpleAction::new("refresh", None);
        act_refresh.connect_activate(move |_, _| {
            if !st_ref.borrow().actions_enabled() {
                show_toast(&toast_ref, "Please wait for the current operation to finish");
                return;
            }
            send_ref(AppCommand::RefreshMetadata);
            send_ref(AppCommand::LoadUpdates);
        });
        window.add_action(&act_refresh);
    }
    {
        let win_weak = window.downgrade();
        let st_prefs = state.clone();
        let send_prefs = send_cmd.clone();
        let user_sw = user_only_switch.clone();
        let main_up_sw = updates_main_only_switch.clone();
        let all_sw = all_rpms_switch.clone();
        let q_btn = queue_toggle.clone();
        let toast_prefs = toast_overlay.clone();
        let act_prefs = gtk::gio::SimpleAction::new("preferences", None);
        act_prefs.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                show_preferences_dialog(
                    &win,
                    &st_prefs,
                    &PreferencesControls {
                        user_only_switch: &user_sw,
                        updates_main_only_switch: &main_up_sw,
                        all_rpms_switch: &all_sw,
                        queue_toggle: &q_btn,
                    },
                    &send_prefs,
                    &toast_prefs,
                );
            }
        });
        window.add_action(&act_prefs);
    }
    {
        let win_weak = window.downgrade();
        let act_about = gtk::gio::SimpleAction::new("about", None);
        act_about.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                let about = adw::AboutDialog::builder()
                    .application_name("Veloce")
                    .application_icon("io.github.veloce.App")
                    .version(env!("CARGO_PKG_VERSION"))
                    .developer_name("Veloce Contributors")
                    .license_type(gtk::License::Gpl30)
                    .website("https://github.com/dev-Aatif/Veloce")
                    .issue_url("https://github.com/dev-Aatif/Veloce/issues")
                    .comments("A fast, GNOME-native DNF5 RPM package manager for Fedora.")
                    .build();
                about.present(Some(&win));
            }
        });
        window.add_action(&act_about);
    }
    {
        let win_weak = window.downgrade();
        let act_shortcuts = gtk::gio::SimpleAction::new("shortcuts", None);
        act_shortcuts.connect_activate(move |_, _| {
            if let Some(win) = win_weak.upgrade() {
                show_shortcuts_dialog(&win);
            }
        });
        window.add_action(&act_shortcuts);
    }

    // Adaptive breakpoint for narrow windows (handled after refresh_visible_lists below)

    // Clear active detail state when user navigates back
    {
        let state = state.clone();
        nav_view.connect_popped(move |_, _| {
            let mut st = state.borrow_mut();
            st.active_detail_pkg = None;
            st.active_detail_arch = None;
            st.active_detail_base = None;
            st.active_detail_handle = None;
            st.active_detail_loading = false;
        });
    }

    let sync_search_view = {
        let state = state.clone();
        let search_store = search_store.clone();
        let search_list_scroll = search_list_scroll.clone();
        let search_status = search_status.clone();
        let search_count_label = search_count_label.clone();
        let search_entry = search_entry.clone();
        Rc::new(move || {
            let st = state.borrow();
            let q_len = search_entry.text().trim().len();
            if q_len < 2 {
                search_store.remove_all();
                search_count_label.set_visible(false);
                search_list_scroll.set_visible(false);
                search_status.set_title("Search RPM Packages");
                search_status.set_description(Some(
                    "Type at least 2 characters to search enabled repositories.",
                ));
                search_status.set_visible(true);
                return;
            }
            if st.search_pending && st.search_results.is_empty() {
                search_count_label.set_visible(false);
                search_list_scroll.set_visible(false);
                search_status.set_title("Searching…");
                search_status.set_description(None);
                search_status.set_visible(true);
                return;
            }
            let count = st.search_results.len();
            let has_results = count > 0;
            search_list_scroll.set_visible(has_results);
            search_status.set_visible(!has_results);
            search_count_label.set_visible(has_results);
            if has_results {
                let text = if count >= SEARCH_RESULT_LIMIT {
                    format!(
                        "Showing top {SEARCH_RESULT_LIMIT} matches — refine your search to narrow results"
                    )
                } else {
                    pluralize(count, "matching package", "matching packages")
                };
                search_count_label.set_label(&text);
            } else {
                search_status.set_title("No Matching Packages");
                search_status.set_description(Some(
                    "Try a different query or enable All RPMs for libraries and -devel packages.",
                ));
            }
            let entries: Vec<PackageRowObject> = st
                .search_results
                .iter()
                .map(|pkg| {
                    PackageRowObject::new(PackageRowEntry::new(
                        pkg.clone(),
                        false,
                        None,
                        st.queue_mode,
                        st.queue.get(&pkg.name, &pkg.arch),
                        st.actions_enabled(),
                        st.compact_rows,
                    ))
                })
                .collect();
            search_store.splice(0, search_store.n_items(), &entries);
        })
    };

    let sync_updates_view = {
        let state = state.clone();
        let updates_store = updates_store.clone();
        let updates_list_scroll = updates_list_scroll.clone();
        let updates_status = updates_status.clone();
        let updates_page = updates_page.clone();
        let update_all_btn = update_all_btn.clone();
        let updates_filter_bar = updates_filter_bar.clone();
        let queue_visible_btn = queue_visible_btn.clone();
        let updates_count_label = updates_count_label.clone();
        Rc::new(move || {
            let st = state.borrow();
            if !st.updates_loaded {
                updates_filter_bar.set_visible(false);
                queue_visible_btn.set_visible(false);
                updates_count_label.set_visible(false);
                updates_list_scroll.set_visible(false);
                updates_status.set_visible(true);
                update_all_btn.set_sensitive(false);
                return;
            }
            let total = st.updates.len();
            let has_updates = total > 0;
            updates_page.set_badge_number(total as u32);
            update_all_btn.set_sensitive(has_updates && st.actions_enabled());
            updates_filter_bar.set_visible(has_updates);

            if !has_updates {
                queue_visible_btn.set_visible(false);
                updates_count_label.set_visible(false);
                updates_list_scroll.set_visible(false);
                updates_status.set_title("System Up to Date");
                updates_status.set_description(Some("No RPM updates are currently available."));
                updates_status.set_visible(true);
                updates_store.remove_all();
                return;
            }

            let filter = st.updates_filter.trim();
            let effective_main_only = st.updates_main_only && st.installed_loaded;
            let primary_keys = if effective_main_only {
                collect_primary_installed_keys(&st.installed)
            } else {
                HashSet::new()
            };
            let installed_versions = collect_installed_versions(&st.updates, &st.installed);
            let mut scope_total = 0usize;
            let entries: Vec<PackageRowObject> = st
                .updates
                .iter()
                .filter(|p| {
                    !effective_main_only
                        || primary_keys.contains(&(p.name.as_str(), p.arch.as_str()))
                })
                .inspect(|_| scope_total += 1)
                .filter(|p| {
                    filter.is_empty()
                        || contains_ascii_icase(&p.name, filter)
                        || contains_ascii_icase(&p.summary, filter)
                })
                .map(|pkg| {
                    let old_ver = installed_versions
                        .get(&(pkg.name.as_str(), pkg.arch.as_str()))
                        .cloned();
                    PackageRowObject::new(PackageRowEntry::new(
                        pkg.clone(),
                        true,
                        old_ver,
                        st.queue_mode,
                        st.queue.get(&pkg.name, &pkg.arch),
                        st.actions_enabled(),
                        st.compact_rows,
                    ))
                })
                .collect();
            let shown = entries.len();
            let empty = shown == 0;
            queue_visible_btn.set_visible(st.queue_mode && !empty);
            queue_visible_btn.set_sensitive(st.actions_enabled());
            updates_list_scroll.set_visible(!empty);
            updates_status.set_visible(empty);
            updates_count_label.set_visible(true);
            updates_count_label.set_label(&format_updates_summary(
                shown,
                scope_total,
                total,
                effective_main_only,
                filter,
            ));
            if empty {
                if effective_main_only && scope_total == 0 && filter.is_empty() {
                    updates_status.set_title("Only Dependency Updates Available");
                    updates_status.set_description(Some(
                        "Disable Main packages to inspect sub-package and library updates, or click Update All.",
                    ));
                } else if effective_main_only && !filter.is_empty() {
                    updates_status.set_title("No Matching Main Updates");
                    updates_status.set_description(Some(
                        "Try clearing the filter or disabling Main packages to search all updates.",
                    ));
                } else {
                    updates_status.set_title("No Matching Updates");
                    updates_status.set_description(Some(
                        "Try clearing the filter to view all available updates.",
                    ));
                }
            }
            updates_store.splice(0, updates_store.n_items(), &entries);
        })
    };

    let sync_installed_view = {
        let state = state.clone();
        let installed_store = installed_store.clone();
        let installed_list_scroll = installed_list_scroll.clone();
        let installed_status = installed_status.clone();
        let installed_count_label = installed_count_label.clone();
        Rc::new(move || {
            let st = state.borrow();
            if !st.installed_loaded {
                installed_count_label.set_visible(false);
                installed_list_scroll.set_visible(false);
                installed_status.set_visible(true);
                return;
            }
            let filter = st.installed_filter.trim();
            let mut scope_total = 0usize;
            let entries: Vec<PackageRowObject> = st
                .installed
                .iter()
                .filter(|p| !st.user_installed_only || p.is_user_installed())
                .inspect(|_| scope_total += 1)
                .filter(|p| {
                    filter.is_empty()
                        || contains_ascii_icase(&p.name, filter)
                        || contains_ascii_icase(&p.summary, filter)
                })
                .map(|pkg| {
                    PackageRowObject::new(PackageRowEntry::new(
                        pkg.clone(),
                        false,
                        None,
                        st.queue_mode,
                        st.queue.get(&pkg.name, &pkg.arch),
                        st.actions_enabled(),
                        st.compact_rows,
                    ))
                })
                .collect();
            let shown = entries.len();
            let empty = shown == 0;
            installed_list_scroll.set_visible(!empty);
            installed_status.set_visible(empty);
            installed_count_label.set_visible(st.installed_loaded && (!empty || scope_total > 0));
            if st.installed_loaded {
                installed_count_label.set_label(&format_installed_summary(
                    shown,
                    scope_total,
                    st.installed.len(),
                    st.user_installed_only,
                    filter,
                ));
            }
            if empty {
                installed_status.set_title("No Matching Installed Packages");
                installed_status.set_description(Some(
                    "Try clearing the filter or disabling User-installed only.",
                ));
            }
            installed_store.splice(0, installed_store.n_items(), &entries);
        })
    };

    let sync_detail_view = {
        let state = state.clone();
        let handle_action = handle_pkg_action.clone();
        let nav_view = nav_view.clone();
        Rc::new(move || {
            if nav_view
                .visible_page()
                .and_then(|p| p.tag())
                .as_deref()
                != Some("detail")
            {
                return;
            }
            let detail_data = {
                let st = state.borrow();
                match (&st.active_detail_handle, &st.active_detail_base) {
                    (Some(handle), Some(pkg)) => Some((
                        handle.clone(),
                        pkg.clone(),
                        detail_view_state(&st, pkg, st.active_detail_loading),
                    )),
                    _ => None,
                }
            };
            if let Some((handle, pkg, view)) = detail_data {
                handle.update(&pkg, &view, &handle_action);
            }
        })
    };

    // Update row presentation (queued badges, queue mode, sensitivity, compact layout) in place
    // so GtkListView preserves scroll position and avoids re-splicing ListStores.
    let refresh_visible_lists: Rc<dyn Fn()> = {
        let state = state.clone();
        let search_store = search_store.clone();
        let updates_store = updates_store.clone();
        let installed_store = installed_store.clone();
        let sync_detail = sync_detail_view.clone();
        Rc::new(move || {
            {
                let st = state.borrow();
                sync_store_presentation(&search_store, &st);
                sync_store_presentation(&updates_store, &st);
                sync_store_presentation(&installed_store, &st);
            }
            sync_detail();
        })
    };
    *refresh_slot.borrow_mut() = Some(refresh_visible_lists.clone());

    // Wire breakpoint compact mode after refresh_visible_lists exists
    if let Ok(cond) = adw::BreakpointCondition::parse("max-width: 580sp") {
        let bp = adw::Breakpoint::new(cond);
        bp.add_setter(&view_switcher_bar, "reveal", Some(&true.to_value()));
        bp.add_setter(&view_switcher, "visible", Some(&false.to_value()));
        bp.add_setter(
            &updates_filter_bar,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        let st_apply = state.clone();
        let ref_apply = refresh_visible_lists.clone();
        bp.connect_apply(move |_| {
            st_apply.borrow_mut().compact_rows = true;
            ref_apply();
        });
        let st_unapply = state.clone();
        let ref_unapply = refresh_visible_lists.clone();
        bp.connect_unapply(move |_| {
            st_unapply.borrow_mut().compact_rows = false;
            ref_unapply();
        });
        window.add_breakpoint(bp);
    }

    // Debounced search
    {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let sync_search = sync_search_view.clone();
        search_entry.connect_search_changed(move |entry| {
            let query = entry.text().to_string();
            if let Some(id) = state.borrow_mut().search_debounce.take() {
                id.remove();
            }
            if query.trim().len() < 2 {
                {
                    let mut st = state.borrow_mut();
                    st.search_pending = false;
                    st.search_results.clear();
                }
                sync_search();
                return;
            }
            state.borrow_mut().search_pending = true;
            sync_search();
            let st_clone = state.clone();
            let send = send_cmd.clone();
            let source_id = gtk::glib::timeout_add_local_once(Duration::from_millis(250), move || {
                let include_low_level = {
                    let mut st = st_clone.borrow_mut();
                    st.search_debounce = None;
                    st.include_low_level_search
                };
                send(AppCommand::Search {
                    query,
                    include_low_level,
                });
            });
            state.borrow_mut().search_debounce = Some(source_id);
        });
    }

    // All RPMs switch
    {
        let state = state.clone();
        let search_entry = search_entry.clone();
        let send_cmd = send_cmd.clone();
        let sync_search = sync_search_view.clone();
        all_rpms_switch.connect_active_notify(move |sw| {
            state.borrow_mut().include_low_level_search = sw.is_active();
            let query = search_entry.text().to_string();
            if query.trim().len() >= 2 {
                state.borrow_mut().search_pending = true;
                sync_search();
                if !send_cmd(AppCommand::Search {
                    query,
                    include_low_level: sw.is_active(),
                }) {
                    state.borrow_mut().search_pending = false;
                    sync_search();
                }
            }
        });
    }

    // User-installed toggle (filters in-memory without re-querying D-Bus)
    {
        let state = state.clone();
        let sync_installed = sync_installed_view.clone();
        user_only_switch.connect_active_notify(move |sw| {
            state.borrow_mut().user_installed_only = sw.is_active();
            sync_installed();
        });
    }

    // Debounced installed filter
    {
        let state = state.clone();
        let sync_installed = sync_installed_view.clone();
        installed_filter_entry.connect_search_changed(move |entry| {
            let text = entry.text().to_string();
            if let Some(id) = state.borrow_mut().installed_debounce.take() {
                id.remove();
            }
            let st_clone = state.clone();
            let sync = sync_installed.clone();
            let source_id = gtk::glib::timeout_add_local_once(Duration::from_millis(150), move || {
                {
                    let mut st = st_clone.borrow_mut();
                    st.installed_debounce = None;
                    st.installed_filter = text;
                }
                sync();
            });
            state.borrow_mut().installed_debounce = Some(source_id);
        });
    }

    // Debounced updates filter
    {
        let state = state.clone();
        let sync_updates = sync_updates_view.clone();
        updates_filter_entry.connect_search_changed(move |entry| {
            let text = entry.text().to_string();
            if let Some(id) = state.borrow_mut().updates_debounce.take() {
                id.remove();
            }
            let st_clone = state.clone();
            let sync = sync_updates.clone();
            let source_id = gtk::glib::timeout_add_local_once(Duration::from_millis(150), move || {
                {
                    let mut st = st_clone.borrow_mut();
                    st.updates_debounce = None;
                    st.updates_filter = text;
                }
                sync();
            });
            state.borrow_mut().updates_debounce = Some(source_id);
        });
    }

    // Updates tab buttons
    {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let toast_overlay = toast_overlay.clone();
        refresh_btn.connect_clicked(move |_| {
            if !state.borrow().actions_enabled() {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            send_cmd(AppCommand::RefreshMetadata);
            send_cmd(AppCommand::LoadUpdates);
        });
    }
    {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let sync_controls = sync_tx_controls.clone();
        let refresh_lists = refresh_visible_lists.clone();
        let toast_overlay = toast_overlay.clone();
        update_all_btn.connect_clicked(move |_| {
            if !state.borrow().actions_enabled() {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            let specs: Vec<String> = state
                .borrow()
                .updates
                .iter()
                .map(|p| package_spec(&p.name, &p.arch))
                .collect();
            if !specs.is_empty() {
                let allow_erasing = {
                    let mut st = state.borrow_mut();
                    st.prepare_in_progress = true;
                    st.last_prepared_from_queue = false;
                    st.last_prepared_request = Some((vec![], vec![], specs.clone()));
                    st.default_allow_erasing
                };
                sync_controls();
                refresh_lists();
                if !send_cmd(AppCommand::PrepareTransaction {
                    install: vec![],
                    remove: vec![],
                    upgrade: specs,
                    allow_erasing,
                }) {
                    state.borrow_mut().prepare_in_progress = false;
                    sync_controls();
                    refresh_lists();
                }
            }
        });
    }

    // Main packages toggle on Updates (filters in-memory without re-querying D-Bus)
    {
        let state = state.clone();
        let sync_updates = sync_updates_view.clone();
        updates_main_only_switch.connect_active_notify(move |sw| {
            state.borrow_mut().updates_main_only = sw.is_active();
            sync_updates();
        });
    }

    // Queue mode controls
    let queue_visible_for_store: Rc<dyn Fn(&gtk::gio::ListStore)> = {
        let state = state.clone();
        let queue_toggle = queue_toggle.clone();
        let sync_banner = sync_queue_banner.clone();
        let refresh_lists = refresh_visible_lists.clone();
        let toast_overlay = toast_overlay.clone();
        Rc::new(move |store: &gtk::gio::ListStore| {
            if !state.borrow().actions_enabled() {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            let items: Vec<(String, String, QueueAction)> = (0..store.n_items())
                .filter_map(|idx| {
                    store
                        .item(idx)
                        .and_downcast::<PackageRowObject>()
                        .and_then(|obj| obj.pkg_and_action())
                        .map(|(pkg, action)| (pkg.name, pkg.arch, action))
                })
                .collect();
            if items.is_empty() {
                return;
            }
            if !state.borrow().queue_mode {
                queue_toggle.set_active(true);
            }
            let (added, count) = state.borrow_mut().queue.toggle_batch(&items);
            if count > 0 {
                let msg = if added {
                    format!("Queued {} visible", pluralize(count, "package", "packages"))
                } else {
                    format!(
                        "Removed {} visible from queue",
                        pluralize(count, "package", "packages")
                    )
                };
                show_toast(&toast_overlay, &msg);
            }
            sync_banner();
            refresh_lists();
        })
    };
    {
        let queue_visible = queue_visible_for_store.clone();
        let updates_store = updates_store.clone();
        queue_visible_btn.connect_clicked(move |_| {
            queue_visible(&updates_store);
        });
    }
    {
        let state = state.clone();
        let sync_banner = sync_queue_banner.clone();
        let refresh_lists = refresh_visible_lists.clone();
        let queue_visible_btn = queue_visible_btn.clone();
        let updates_store = updates_store.clone();
        queue_toggle.connect_toggled(move |btn| {
            state.borrow_mut().queue_mode = btn.is_active();
            queue_visible_btn.set_visible(btn.is_active() && updates_store.n_items() > 0);
            sync_banner();
            refresh_lists();
        });
    }
    {
        let state = state.clone();
        let sync_banner = sync_queue_banner.clone();
        let refresh_lists = refresh_visible_lists.clone();
        queue_clear_btn.connect_clicked(move |_| {
            state.borrow_mut().queue.clear();
            sync_banner();
            refresh_lists();
        });
    }
    {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let sync_controls = sync_tx_controls.clone();
        let refresh_lists = refresh_visible_lists.clone();
        let toast_overlay = toast_overlay.clone();
        queue_apply_btn.connect_clicked(move |_| {
            if !state.borrow().actions_enabled() {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            let (install, remove, upgrade) = state.borrow().queue.partition();
            if !install.is_empty() || !remove.is_empty() || !upgrade.is_empty() {
                let allow_erasing = {
                    let mut st = state.borrow_mut();
                    st.prepare_in_progress = true;
                    st.last_prepared_from_queue = true;
                    st.last_prepared_request =
                        Some((install.clone(), remove.clone(), upgrade.clone()));
                    st.default_allow_erasing
                };
                sync_controls();
                refresh_lists();
                if !send_cmd(AppCommand::PrepareTransaction {
                    install,
                    remove,
                    upgrade,
                    allow_erasing,
                }) {
                    state.borrow_mut().prepare_in_progress = false;
                    sync_controls();
                    if let Some(cb) = refresh_slot.borrow().as_ref() {
                        cb();
                    }
                }
            }
        });
    }
    {
        let send_cmd = send_cmd.clone();
        let cancel_btn = progress_cancel_btn.clone();
        let plabel = progress_label.clone();
        progress_cancel_btn.connect_clicked(move |_| {
            cancel_btn.set_sensitive(false);
            plabel.set_label("Cancelling transaction…");
            send_cmd(AppCommand::CancelTransaction);
        });
    }

    // COPR validation and add (only clears entry on AppEvent::CoprAdded)
    {
        copr_entry.connect_changed(|entry| {
            let text = entry.text();
            let trimmed = text.trim();
            if trimmed.is_empty() || is_valid_copr_slug(trimmed) {
                entry.remove_css_class("error");
            } else {
                entry.add_css_class("error");
            }
        });
    }
    {
        let state = state.clone();
        let send_cmd = send_cmd.clone();
        let toast_overlay = toast_overlay.clone();
        copr_entry.connect_apply(move |entry| {
            if !state.borrow().actions_enabled() {
                show_toast(&toast_overlay, "Please wait for the current operation to finish");
                return;
            }
            let slug = entry.text().trim().to_string();
            if slug.is_empty() {
                return;
            }
            if !is_valid_copr_slug(&slug) {
                entry.add_css_class("error");
                show_toast(
                    &toast_overlay,
                    "Invalid COPR format — expected owner/project",
                );
                return;
            }
            entry.remove_css_class("error");
            send_cmd(AppCommand::AddCopr { slug });
        });
    }

    connect_entry_to_list(&search_entry, &search_list_view);
    connect_entry_to_list(&updates_filter_entry, &updates_list_view);
    connect_entry_to_list(&installed_filter_entry, &installed_list_view);

    // Keyboard shortcuts: Ctrl+F focuses search/filter, Ctrl+Shift+Q toggles Queue Mode,
    // Ctrl+Shift+A queues/unqueues all visible rows, Ctrl+Enter applies queue, Alt+1..4 switches
    // tabs, and Escape pops back from detail view. F5/Ctrl+R (refresh), Ctrl+, (preferences) and
    // Ctrl+Q (quit) are registered as action accelerators so the menu displays them.
    app.set_accels_for_action("win.refresh", &["F5", "<Control>r"]);
    app.set_accels_for_action("win.preferences", &["<Control>comma"]);
    app.set_accels_for_action("win.shortcuts", &["<Control>question"]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    if app.lookup_action("quit").is_none() {
        let quit = gtk::gio::SimpleAction::new("quit", None);
        let app_weak = app.downgrade();
        quit.connect_activate(move |_, _| {
            if let Some(app) = app_weak.upgrade() {
                app.quit();
            }
        });
        app.add_action(&quit);
    }
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.set_scope(gtk::ShortcutScope::Managed);
    if let Some(trigger) = gtk::ShortcutTrigger::parse_string("<Control>f") {
        let stack_ref = stack.clone();
        let search_ref = search_entry.clone();
        let updates_bar_ref = updates_filter_bar.clone();
        let updates_ref = updates_filter_entry.clone();
        let installed_ref = installed_filter_entry.clone();
        let nav_ref = nav_view.clone();
        let root_ref = root_nav_page.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(trigger),
            Some(gtk::CallbackAction::new(move |_, _| {
                if nav_ref
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    == Some("detail")
                {
                    nav_ref.pop_to_page(&root_ref);
                }
                match stack_ref.visible_child_name().as_deref() {
                    Some("installed") => {
                        installed_ref.grab_focus();
                    }
                    Some("updates") if updates_bar_ref.is_visible() => {
                        updates_ref.grab_focus();
                    }
                    _ => {
                        stack_ref.set_visible_child_name("search");
                        search_ref.grab_focus();
                    }
                }
                gtk::glib::Propagation::Stop
            })),
        ));
    }
    if let Some(trigger) = gtk::ShortcutTrigger::parse_string("<Control><Shift>q") {
        let q_btn = queue_toggle.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(trigger),
            Some(gtk::CallbackAction::new(move |_, _| {
                q_btn.set_active(!q_btn.is_active());
                gtk::glib::Propagation::Stop
            })),
        ));
    }
    if let Some(trigger) = gtk::ShortcutTrigger::parse_string("<Control><Shift>a") {
        let stack_ref = stack.clone();
        let search_store = search_store.clone();
        let updates_store = updates_store.clone();
        let installed_store = installed_store.clone();
        let queue_visible = queue_visible_for_store.clone();
        let nav_ref = nav_view.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(trigger),
            Some(gtk::CallbackAction::new(move |_, _| {
                if nav_ref
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    == Some("detail")
                {
                    return gtk::glib::Propagation::Proceed;
                }
                match stack_ref.visible_child_name().as_deref() {
                    Some("search") => {
                        queue_visible(&search_store);
                        gtk::glib::Propagation::Stop
                    }
                    Some("updates") => {
                        queue_visible(&updates_store);
                        gtk::glib::Propagation::Stop
                    }
                    Some("installed") => {
                        queue_visible(&installed_store);
                        gtk::glib::Propagation::Stop
                    }
                    _ => gtk::glib::Propagation::Proceed,
                }
            })),
        ));
    }
    if let Some(trigger) = gtk::ShortcutTrigger::parse_string("<Control>Return") {
        let state = state.clone();
        let apply_btn = queue_apply_btn.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(trigger),
            Some(gtk::CallbackAction::new(move |_, _| {
                let can_apply = {
                    let st = state.borrow();
                    st.queue_mode && !st.queue.is_empty() && st.actions_enabled()
                };
                if can_apply {
                    apply_btn.emit_clicked();
                    gtk::glib::Propagation::Stop
                } else {
                    gtk::glib::Propagation::Proceed
                }
            })),
        ));
    }
    for (accel, page_name) in [
        ("<Alt>1", "search"),
        ("<Alt>2", "updates"),
        ("<Alt>3", "installed"),
        ("<Alt>4", "repos"),
    ] {
        if let Some(trigger) = gtk::ShortcutTrigger::parse_string(accel) {
            let stack_ref = stack.clone();
            let nav_ref = nav_view.clone();
            let root_ref = root_nav_page.clone();
            shortcuts.add_shortcut(gtk::Shortcut::new(
                Some(trigger),
                Some(gtk::CallbackAction::new(move |_, _| {
                    if nav_ref
                        .visible_page()
                        .and_then(|p| p.tag())
                        .as_deref()
                        == Some("detail")
                    {
                        nav_ref.pop_to_page(&root_ref);
                    }
                    stack_ref.set_visible_child_name(page_name);
                    gtk::glib::Propagation::Stop
                })),
            ));
        }
    }
    if let Some(trigger) = gtk::ShortcutTrigger::parse_string("Escape") {
        let nav_ref = nav_view.clone();
        let root_ref = root_nav_page.clone();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            Some(trigger),
            Some(gtk::CallbackAction::new(move |_, _| {
                if nav_ref
                    .visible_page()
                    .and_then(|p| p.tag())
                    .as_deref()
                    == Some("detail")
                {
                    nav_ref.pop_to_page(&root_ref);
                    gtk::glib::Propagation::Stop
                } else {
                    gtk::glib::Propagation::Proceed
                }
            })),
        ));
    }
    window.add_controller(shortcuts);

    // Event loop on GTK main thread
    {
        let state = state.clone();
        let window_weak = window.downgrade();
        let nav_view = nav_view.clone();
        let toast_overlay = toast_overlay.clone();
        let busy_spinner = busy_spinner.clone();
        let busy_label = busy_label.clone();
        let disconnected_banner = disconnected_banner.clone();
        let search_entry = search_entry.clone();
        let updates_status = updates_status.clone();
        let installed_status = installed_status.clone();
        let copr_entry = copr_entry.clone();
        let repos_list = repos_list.clone();
        let progress_revealer = progress_revealer.clone();
        let progress_bar = progress_bar.clone();
        let progress_label = progress_label.clone();
        let progress_cancel_btn = progress_cancel_btn.clone();
        let sync_queue_banner = sync_queue_banner.clone();
        let sync_search = sync_search_view.clone();
        let sync_updates = sync_updates_view.clone();
        let sync_installed = sync_installed_view.clone();
        let sync_detail = sync_detail_view.clone();
        let refresh_lists = refresh_visible_lists.clone();
        let sync_controls = sync_tx_controls.clone();
        let send_cmd = send_cmd.clone();

        gtk::glib::spawn_future_local(async move {
            while let Ok(evt) = evt_rx.recv().await {
                match evt {
                    AppEvent::BackendReady => {
                        disconnected_banner.set_revealed(false);
                        {
                            let st = state.borrow();
                            if !st.updates_loaded {
                                updates_status.set_title("Checking for Updates…");
                                updates_status.set_description(Some(
                                    "Querying enabled repositories via DNF5.",
                                ));
                            }
                            if !st.installed_loaded {
                                installed_status.set_title("Loading Installed Packages…");
                                installed_status.set_description(Some(
                                    "Reading installed RPMs from the system database.",
                                ));
                            }
                        }
                        send_cmd(AppCommand::LoadRepos);
                        send_cmd(AppCommand::LoadUpdates);
                        send_cmd(AppCommand::LoadInstalled);
                    }
                    AppEvent::BackendDisconnected(msg) => {
                        let (updates_loaded, installed_loaded) = {
                            let mut st = state.borrow_mut();
                            st.transaction_in_progress = false;
                            st.transaction_uncancellable = false;
                            st.prepare_in_progress = false;
                            st.repo_toggle_in_flight = false;
                            st.pending_key_prompts.clear();
                            if let Some(dialog) = st.active_key_dialog.take() {
                                dialog.close();
                            }
                            (st.updates_loaded, st.installed_loaded)
                        };
                        if !updates_loaded {
                            updates_status.set_title("Updates Unavailable");
                            updates_status.set_description(Some(
                                "Reconnect to dnf5daemon-server to check for updates.",
                            ));
                        }
                        if !installed_loaded {
                            installed_status.set_title("Installed Packages Unavailable");
                            installed_status.set_description(Some(
                                "Reconnect to dnf5daemon-server to view installed packages.",
                            ));
                        }
                        sync_controls();
                        refresh_lists();
                        progress_revealer.set_reveal_child(false);
                        disconnected_banner.set_title(&concise_disconnect_title(&msg));
                        disconnected_banner.set_revealed(true);
                    }
                    AppEvent::Busy(busy) => {
                        busy_spinner.set_spinning(busy);
                        busy_spinner.set_visible(busy);
                        if !busy {
                            busy_label.set_visible(false);
                        }
                    }
                    AppEvent::BusyStatus(opt_msg) => {
                        if let Some(msg) = opt_msg {
                            busy_label.set_label(&msg);
                            busy_label.set_visible(true);
                        } else {
                            busy_label.set_visible(false);
                        }
                    }
                    AppEvent::SearchResults { query, packages } => {
                        if query.trim() != search_entry.text().trim() {
                            continue;
                        }
                        {
                            let mut st = state.borrow_mut();
                            st.search_pending = false;
                            st.search_results = packages;
                        }
                        sync_search();
                    }
                    AppEvent::PackageDetails(mut pkg) => {
                        let matches_active = {
                            let st = state.borrow();
                            st.active_detail_pkg.as_deref() == Some(pkg.name.as_str())
                                && st
                                    .active_detail_arch
                                    .as_deref()
                                    .is_none_or(|a| a.is_empty() || a == pkg.arch)
                        };
                        if matches_active {
                            {
                                let mut st = state.borrow_mut();
                                if !pkg.is_installed
                                    && st.updates.iter().any(|u| {
                                        u.name == pkg.name
                                            && (pkg.arch.is_empty() || u.arch == pkg.arch)
                                    })
                                {
                                    pkg.is_installed = true;
                                }
                                st.active_detail_base = Some(*pkg);
                                st.active_detail_loading = false;
                            }
                            sync_detail();
                        }
                    }
                    AppEvent::PackageDetailsNotFound { name, arch } => {
                        let matches_active = {
                            let st = state.borrow();
                            st.active_detail_pkg.as_deref() == Some(name.as_str())
                                && st
                                    .active_detail_arch
                                    .as_deref()
                                    .is_none_or(|a| a.is_empty() || a == arch)
                        };
                        if matches_active {
                            state.borrow_mut().active_detail_loading = false;
                            sync_detail();
                        }
                    }
                    AppEvent::UpdatesLoaded(updates) => {
                        {
                            let mut st = state.borrow_mut();
                            st.updates_loaded = true;
                            st.updates = updates;
                        }
                        sync_updates();
                        sync_detail();
                    }
                    AppEvent::InstalledLoaded(installed) => {
                        {
                            let mut st = state.borrow_mut();
                            st.installed_loaded = true;
                            st.installed = installed;
                        }
                        sync_installed();
                        let resync_updates = {
                            let st = state.borrow();
                            if st.updates_loaded {
                                if st.updates_main_only {
                                    true
                                } else {
                                    sync_updates_installed_versions(
                                        &updates_store,
                                        &st.updates,
                                        &st.installed,
                                    );
                                    false
                                }
                            } else {
                                false
                            }
                        };
                        if resync_updates {
                            sync_updates();
                        }
                        sync_detail();
                    }
                    AppEvent::ReposLoaded(repos) => {
                        let was_loaded = {
                            let mut st = state.borrow_mut();
                            let prev = st.repos_loaded_once;
                            st.repos_loaded_once = true;
                            st.repo_toggle_in_flight = false;
                            st.repos = repos.clone();
                            prev
                        };
                        populate_repos_list(&repos_list, &repos, &state, &send_cmd);
                        if was_loaded {
                            send_cmd(AppCommand::LoadUpdates);
                        }
                    }
                    AppEvent::CoprAdded(_slug) => {
                        copr_entry.set_text("");
                        copr_entry.remove_css_class("error");
                    }
                    AppEvent::TransactionPrepared(preview) => {
                        state.borrow_mut().prepare_in_progress = false;
                        sync_controls();
                        refresh_lists();
                        if !preview.has_errors && preview.items.is_empty() {
                            show_toast(&toast_overlay, "No package changes required");
                            send_cmd(AppCommand::ResetGoal);
                            continue;
                        }
                        if let Some(win) = window_weak.upgrade() {
                            let state_cb = state.clone();
                            let send_cb = send_cmd.clone();
                            let rev = progress_revealer.clone();
                            let pbar = progress_bar.clone();
                            let plabel = progress_label.clone();
                            let sync_ctrl = sync_controls.clone();
                            let refresh = refresh_lists.clone();
                            transaction_dialog::show_transaction_preview_dialog(
                                &win,
                                &preview,
                                move |action| match action {
                                    TransactionDialogAction::Apply => {
                                        state_cb.borrow_mut().transaction_in_progress = true;
                                        sync_ctrl();
                                        refresh();
                                        pbar.set_fraction(0.05);
                                        plabel.set_label("Starting transaction…");
                                        rev.set_reveal_child(true);
                                        send_cb(AppCommand::ExecutePreparedTransaction);
                                    }
                                    TransactionDialogAction::RetryAllowErasing => {
                                        if let Some((install, remove, upgrade)) =
                                            state_cb.borrow().last_prepared_request.clone()
                                        {
                                            state_cb.borrow_mut().prepare_in_progress = true;
                                            sync_ctrl();
                                            refresh();
                                            send_cb(AppCommand::PrepareTransaction {
                                                install,
                                                remove,
                                                upgrade,
                                                allow_erasing: true,
                                            });
                                        }
                                    }
                                    TransactionDialogAction::Cancel => {
                                        send_cb(AppCommand::ResetGoal);
                                    }
                                },
                            );
                        }
                    }
                    AppEvent::TransactionPhaseUncancellable => {
                        state.borrow_mut().transaction_uncancellable = true;
                        progress_cancel_btn.set_sensitive(false);
                        progress_cancel_btn.set_tooltip_text(Some(
                            "Cannot cancel once RPM installation has begun",
                        ));
                    }
                    AppEvent::TransactionProgress { fraction, status } => {
                        progress_revealer.set_reveal_child(true);
                        progress_bar.set_fraction(fraction);
                        progress_label.set_label(&status);
                    }
                    AppEvent::KeyImportRequest {
                        key_id,
                        user_ids,
                        fingerprint,
                        url,
                    } => {
                        if let Some(win) = window_weak.upgrade() {
                            state.borrow_mut().pending_key_prompts.push_back(KeyImportPrompt {
                                key_id,
                                user_ids,
                                fingerprint,
                                url,
                            });
                            present_next_key_dialog(&win, &state, &send_cmd);
                        }
                    }
                    AppEvent::TransactionFinished {
                        rpm_applied,
                        message,
                        error_details,
                    } => {
                        let (include_low_level, active_detail, active_arch) = {
                            let mut st = state.borrow_mut();
                            st.transaction_in_progress = false;
                            st.transaction_uncancellable = false;
                            st.prepare_in_progress = false;
                            st.pending_key_prompts.clear();
                            if let Some(dialog) = st.active_key_dialog.take() {
                                dialog.close();
                            }
                            if rpm_applied && st.last_prepared_from_queue {
                                st.queue.clear();
                            }
                            st.last_prepared_from_queue = false;
                            (
                                st.include_low_level_search,
                                st.active_detail_pkg.clone(),
                                st.active_detail_arch.clone(),
                            )
                        };
                        sync_controls();
                        progress_revealer.set_reveal_child(false);
                        if let Some(details) = error_details {
                            if !rpm_applied {
                                show_error(&toast_overlay, &details);
                            } else {
                                show_warning_toast(&toast_overlay, &message, &details);
                            }
                        } else {
                            show_toast(&toast_overlay, &message);
                        }
                        sync_queue_banner();
                        refresh_lists();

                        if rpm_applied {
                            send_cmd(AppCommand::LoadUpdates);
                            send_cmd(AppCommand::LoadInstalled);

                            let active_query = search_entry.text().to_string();
                            if active_query.trim().len() >= 2 {
                                send_cmd(AppCommand::Search {
                                    query: active_query,
                                    include_low_level,
                                });
                            }
                            if let Some(pkg_name) = active_detail
                                && nav_view
                                    .visible_page()
                                    .and_then(|p| p.tag())
                                    .as_deref()
                                    == Some("detail")
                            {
                                state.borrow_mut().active_detail_loading = true;
                                sync_detail();
                                send_cmd(AppCommand::FetchPackageDetails {
                                    name: pkg_name,
                                    arch: active_arch.unwrap_or_default(),
                                    updates_only: false,
                                    prefer_installed: true,
                                });
                            }
                        }
                    }
                    AppEvent::Toast(msg) => {
                        show_toast(&toast_overlay, &msg);
                    }
                    AppEvent::Error(err) => {
                        let (tx_active, rebuild_repos) = {
                            let mut st = state.borrow_mut();
                            st.prepare_in_progress = false;
                            st.search_pending = false;
                            st.active_detail_loading = false;
                            let rebuild = if std::mem::take(&mut st.repo_toggle_in_flight) {
                                Some(st.repos.clone())
                            } else {
                                None
                            };
                            (st.transaction_in_progress, rebuild)
                        };
                        if let Some(repos_snapshot) = rebuild_repos {
                            populate_repos_list(&repos_list, &repos_snapshot, &state, &send_cmd);
                        }
                        sync_controls();
                        if !tx_active {
                            progress_revealer.set_reveal_child(false);
                        }
                        show_error(&toast_overlay, &err);
                        refresh_lists();
                    }
                }
            }
        });
    }

    window.present();
}

struct PreferencesControls<'a> {
    user_only_switch: &'a gtk::Switch,
    updates_main_only_switch: &'a gtk::Switch,
    all_rpms_switch: &'a gtk::Switch,
    queue_toggle: &'a gtk::ToggleButton,
}

fn show_shortcuts_dialog(parent: &adw::ApplicationWindow) {
    let add_group = |page: &adw::PreferencesPage, title: &str, items: &[(&str, &str)]| {
        let group = adw::PreferencesGroup::builder().title(title).build();
        for (label, accel) in items {
            let row = adw::ActionRow::builder().title(*label).build();
            let badge = gtk::Label::builder()
                .label(*accel)
                .css_classes(["caption", "dim-label", "monospace"])
                .valign(gtk::Align::Center)
                .build();
            row.add_suffix(&badge);
            group.add(&row);
        }
        page.add(&group);
    };

    let page = adw::PreferencesPage::new();
    add_group(
        &page,
        "Navigation",
        &[
            ("Switch Tabs", "Alt + 1..4"),
            ("Focus Search or Filter", "Ctrl + F"),
            ("Jump from Filter to List", "Down / Enter"),
            ("Back from Package Details", "Escape"),
            ("Refresh Metadata", "F5 / Ctrl + R"),
        ],
    );
    add_group(
        &page,
        "Package List & Queue",
        &[
            ("Move Between Packages", "j / k · ↑ / ↓"),
            ("Queue or Trigger Selected Row", "Space / x"),
            ("Queue & Advance", "Shift + ↓ / ↑"),
            ("Toggle Queue Mode", "Ctrl + Shift + Q"),
            ("Queue or Unqueue All Visible", "Ctrl + Shift + A"),
            ("Review & Apply Queue", "Ctrl + Enter"),
        ],
    );
    add_group(
        &page,
        "Application",
        &[
            ("Preferences", "Ctrl + ,"),
            ("Keyboard Shortcuts", "Ctrl + ?"),
            ("Quit", "Ctrl + Q"),
        ],
    );

    let dialog = adw::PreferencesDialog::builder()
        .title("Keyboard Shortcuts")
        .search_enabled(false)
        .build();
    dialog.add(&page);
    dialog.present(Some(parent));
}

fn show_preferences_dialog(
    parent: &adw::ApplicationWindow,
    state: &Rc<RefCell<UiState>>,
    controls: &PreferencesControls<'_>,
    send_cmd: &(impl Fn(AppCommand) -> bool + Clone + 'static),
    toast_overlay: &adw::ToastOverlay,
) {
    let user_only_switch = controls.user_only_switch;
    let updates_main_only_switch = controls.updates_main_only_switch;
    let all_rpms_switch = controls.all_rpms_switch;
    let queue_toggle = controls.queue_toggle;
    // The timer on disk is the source of truth (the user may have removed it manually).
    {
        let mut st = state.borrow_mut();
        st.settings.update_notify_interval = crate::notifier::installed_interval();
    }
    let settings = state.borrow().settings.clone();

    let views_group = adw::PreferencesGroup::builder()
        .title("Package Views")
        .build();
    let user_row = adw::SwitchRow::builder()
        .title("User-installed Only by Default")
        .subtitle("Hide automatically pulled dependencies in Installed")
        .active(settings.user_installed_only)
        .build();
    let updates_main_row = adw::SwitchRow::builder()
        .title("Main Packages Only in Updates")
        .subtitle("Hide auto-pulled sub-packages in Updates — updating the main package updates them too")
        .active(settings.updates_main_only)
        .build();
    let all_rpms_row = adw::SwitchRow::builder()
        .title("Show All RPMs in Search")
        .subtitle("Include -devel, libraries, and debug packages by default")
        .active(settings.include_low_level_search)
        .build();
    views_group.add(&user_row);
    views_group.add(&updates_main_row);
    views_group.add(&all_rpms_row);

    let tx_group = adw::PreferencesGroup::builder()
        .title("Transactions")
        .build();
    let queue_row = adw::SwitchRow::builder()
        .title("Start in Queue Mode")
        .subtitle("Stage multiple installs, updates, and removals before applying")
        .active(settings.queue_mode)
        .build();
    let erase_row = adw::SwitchRow::builder()
        .title("Allow Erasing Conflicting Packages")
        .subtitle("Allow DNF5 to remove conflicting installed packages when resolving")
        .active(settings.default_allow_erasing)
        .build();
    tx_group.add(&queue_row);
    tx_group.add(&erase_row);

    let cache_group = adw::PreferencesGroup::builder()
        .title("Repository Cache")
        .build();
    let refresh_row = adw::ActionRow::builder()
        .title("Expire &amp; Refresh Metadata")
        .subtitle("Force DNF5 to re-fetch repository metadata")
        .build();
    let refresh_btn = gtk::Button::builder()
        .label("Refresh")
        .valign(gtk::Align::Center)
        .build();
    refresh_row.add_suffix(&refresh_btn);
    cache_group.add(&refresh_row);

    let notify_group = adw::PreferencesGroup::builder()
        .title("Update Notifications")
        .description(
            "Get a desktop notification when RPM updates are available. Veloce checks in the \
             background with a systemd user timer and does not stay running.",
        )
        .build();
    let notify_model = gtk::StringList::new(
        &NotifyInterval::ALL
            .iter()
            .map(|i| i.label())
            .collect::<Vec<_>>(),
    );
    let notify_row = adw::ComboRow::builder()
        .title("Check for Updates")
        .subtitle("How often to check and notify")
        .model(&notify_model)
        .selected(settings.update_notify_interval.index())
        .build();
    notify_group.add(&notify_row);

    let app_group = adw::PreferencesGroup::builder()
        .title("Veloce Application")
        .build();
    let version_row = adw::ActionRow::builder()
        .title(format!("Version v{}", env!("CARGO_PKG_VERSION")))
        .subtitle("Updates managed by your system package manager (DNF)")
        .build();
    app_group.add(&version_row);

    let page = adw::PreferencesPage::new();
    page.add(&views_group);
    page.add(&tx_group);
    page.add(&cache_group);
    page.add(&notify_group);
    page.add(&app_group);

    let dialog = adw::PreferencesDialog::builder()
        .title("Preferences")
        .build();
    dialog.add(&page);

    {
        let st = state.clone();
        let sw = user_only_switch.clone();
        user_row.connect_active_notify(move |row| {
            let active = row.is_active();
            {
                let mut s = st.borrow_mut();
                s.settings.user_installed_only = active;
                s.settings.save();
            }
            sw.set_active(active);
        });
    }
    {
        let st = state.clone();
        let sw = updates_main_only_switch.clone();
        updates_main_row.connect_active_notify(move |row| {
            let active = row.is_active();
            {
                let mut s = st.borrow_mut();
                s.settings.updates_main_only = active;
                s.settings.save();
            }
            sw.set_active(active);
        });
    }
    {
        let st = state.clone();
        let sw = all_rpms_switch.clone();
        all_rpms_row.connect_active_notify(move |row| {
            let active = row.is_active();
            {
                let mut s = st.borrow_mut();
                s.settings.include_low_level_search = active;
                s.settings.save();
            }
            sw.set_active(active);
        });
    }
    {
        let st = state.clone();
        let btn = queue_toggle.clone();
        queue_row.connect_active_notify(move |row| {
            let active = row.is_active();
            {
                let mut s = st.borrow_mut();
                s.settings.queue_mode = active;
                s.settings.save();
            }
            btn.set_active(active);
        });
    }
    {
        let st = state.clone();
        erase_row.connect_active_notify(move |row| {
            let active = row.is_active();
            let mut s = st.borrow_mut();
            s.default_allow_erasing = active;
            s.settings.default_allow_erasing = active;
            s.settings.save();
        });
    }
    {
        let st = state.clone();
        let send = send_cmd.clone();
        let toast = toast_overlay.clone();
        let dlg = dialog.clone();
        refresh_btn.connect_clicked(move |_| {
            if !st.borrow().actions_enabled() {
                show_toast(&toast, "Please wait for the current operation to finish");
                return;
            }
            send(AppCommand::RefreshMetadata);
            send(AppCommand::LoadUpdates);
            dlg.close();
        });
    }
    {
        let st = state.clone();
        let toast = toast_overlay.clone();
        // Set while reverting the row after a failure so the handler doesn't re-apply.
        let reverting = Rc::new(std::cell::Cell::new(false));
        notify_row.connect_selected_notify(move |row| {
            if reverting.get() {
                return;
            }
            let interval = NotifyInterval::from_index(row.selected());
            if interval == st.borrow().settings.update_notify_interval {
                return;
            }
            row.set_sensitive(false);
            let st = st.clone();
            let toast = toast.clone();
            let row = row.clone();
            let reverting = reverting.clone();
            gtk::glib::spawn_future_local(async move {
                let result = gtk::gio::spawn_blocking(move || crate::notifier::apply(interval))
                    .await
                    .map_err(|_| anyhow::anyhow!("notification setup task panicked"))
                    .and_then(|r| r);
                match result {
                    Ok(message) => {
                        let mut s = st.borrow_mut();
                        s.settings.update_notify_interval = interval;
                        s.settings.save();
                        drop(s);
                        show_toast(&toast, &message);
                    }
                    Err(err) => {
                        let previous = st.borrow().settings.update_notify_interval;
                        reverting.set(true);
                        row.set_selected(previous.index());
                        reverting.set(false);
                        show_error(&toast, &format!("{err:#}"));
                    }
                }
                row.set_sensitive(true);
            });
        });
    }

    dialog.present(Some(parent));
}

const APP_ICON_SVG: &[u8] =
    include_bytes!("../../data/icons/hicolor/scalable/apps/io.github.veloce.App.svg");

fn register_app_icon(window: &adw::ApplicationWindow) {
    let theme = gtk::IconTheme::for_display(&WidgetExt::display(window));
    #[cfg(debug_assertions)]
    {
        let manifest_icons =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons"));
        if manifest_icons.is_dir() {
            theme.add_search_path(manifest_icons);
        }
    }
    if theme.has_icon("io.github.veloce.App") {
        return;
    }
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")))
    {
        let user_icons = data_home.join("icons");
        let hicolor_dir = user_icons.join("hicolor");
        let scalable_dir = hicolor_dir.join("scalable/apps");
        if std::fs::create_dir_all(&scalable_dir).is_ok() {
            let icon_file = scalable_dir.join("io.github.veloce.App.svg");
            if !icon_file.exists() {
                let _ = std::fs::write(&icon_file, APP_ICON_SVG);
            }
            let index_dst = hicolor_dir.join("index.theme");
            let index_src = std::path::Path::new("/usr/share/icons/hicolor/index.theme");
            if !index_dst.exists() && index_src.is_file() {
                let _ = std::fs::copy(index_src, &index_dst);
            }
        }
        theme.add_search_path(&user_icons);
    }
}

fn present_next_key_dialog(
    window: &adw::ApplicationWindow,
    state: &Rc<RefCell<UiState>>,
    send_cmd: &(impl Fn(AppCommand) -> bool + Clone + 'static),
) {
    let prompt = {
        let mut st = state.borrow_mut();
        if st.active_key_dialog.is_some() {
            return;
        }
        match st.pending_key_prompts.pop_front() {
            Some(p) => p,
            None => return,
        }
    };

    let owner = if prompt.user_ids.is_empty() {
        "Unknown signer".to_string()
    } else {
        prompt.user_ids.join(", ")
    };
    let body = format!("Signer: {owner}\nSource: {}", prompt.url);
    let fingerprint_label = gtk::Label::builder()
        .label(format!(
            "Fingerprint\n{}",
            format_fingerprint(&prompt.fingerprint)
        ))
        .css_classes(["monospace"])
        .selectable(true)
        .wrap(true)
        .xalign(0.0)
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading("Import Repository GPG Key?")
        .body(body)
        .extra_child(&fingerprint_label)
        .build();
    dialog.add_response("reject", "Reject");
    dialog.add_response("import", "Trust & Import");
    dialog.set_default_response(Some("reject"));
    dialog.set_close_response("reject");
    state.borrow_mut().active_key_dialog = Some(dialog.clone());

    let send = send_cmd.clone();
    let st_dlg = state.clone();
    let win_weak = window.downgrade();
    let key_id = prompt.key_id;
    dialog.connect_response(None, move |_, resp| {
        // Only confirm if the dialog was still active (not closed programmatically).
        if st_dlg.borrow_mut().active_key_dialog.take().is_none() {
            return;
        }
        send(AppCommand::ConfirmRepoKey {
            key_id: key_id.clone(),
            confirmed: resp == "import",
        });
        if let Some(win) = win_weak.upgrade() {
            present_next_key_dialog(&win, &st_dlg, &send);
        }
    });
    dialog.present(Some(window));
}

fn show_warning_toast(overlay: &adw::ToastOverlay, message: &str, details: &str) {
    let toast = adw::Toast::new(message);
    toast.set_use_markup(false);
    toast.set_timeout(10);
    toast.set_button_label(Some("Details"));
    let overlay_weak = overlay.downgrade();
    let details = details.to_string();
    toast.connect_button_clicked(move |_| {
        if let Some(overlay) = overlay_weak.upgrade() {
            show_error_details(&overlay, &details);
        }
    });
    overlay.add_toast(toast);
}

fn show_toast(overlay: &adw::ToastOverlay, message: &str) {
    let toast = adw::Toast::new(message);
    toast.set_use_markup(false);
    overlay.add_toast(toast);
}

/// Shows a plain-language error toast. When the raw error carries more detail than the summary,
/// the toast offers a "Details" button that opens a dialog with the full text and a copy action.
fn show_error(overlay: &adw::ToastOverlay, raw: &str) {
    let err = humanize_error(raw);
    let toast = adw::Toast::new(&err.summary);
    toast.set_use_markup(false);
    toast.set_timeout(10);
    if err.details != err.summary {
        toast.set_button_label(Some("Details"));
        let overlay_weak = overlay.downgrade();
        let details = err.details.clone();
        toast.connect_button_clicked(move |_| {
            if let Some(overlay) = overlay_weak.upgrade() {
                show_error_details(&overlay, &details);
            }
        });
    }
    overlay.add_toast(toast);
}

fn show_error_details(overlay: &adw::ToastOverlay, details: &str) {
    let label = gtk::Label::builder()
        .label(details)
        .css_classes(["monospace"])
        .selectable(true)
        .wrap(true)
        .xalign(0.0)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    let scrolled = gtk::ScrolledWindow::builder()
        .min_content_height(80)
        .max_content_height(260)
        .propagate_natural_height(true)
        .child(&label)
        .css_classes(["card"])
        .build();
    let dialog = adw::AlertDialog::builder()
        .heading("Error Details")
        .extra_child(&scrolled)
        .build();
    dialog.add_response("close", "Close");
    dialog.add_response("copy", "Copy Details");
    dialog.set_default_response(Some("close"));
    dialog.set_close_response("close");
    let overlay_weak = overlay.downgrade();
    let text = details.to_string();
    dialog.connect_response(Some("copy"), move |_, _| {
        if let Some(overlay) = overlay_weak.upgrade() {
            overlay.clipboard().set_text(&text);
            show_toast(&overlay, "Error details copied");
        }
    });
    dialog.present(Some(overlay));
}

fn concise_disconnect_title(raw: &str) -> String {
    if raw.contains("ServiceUnknown") || raw.contains("NameHasNoOwner") {
        "dnf5daemon-server unavailable — install or start dnf5daemon-server".into()
    } else if raw.contains("failed to connect to system D-Bus") {
        "Could not connect to system D-Bus".into()
    } else if raw.contains("AccessDenied") || raw.contains("Polkit") {
        "Authorization failed for dnf5daemon-server".into()
    } else {
        "Disconnected from dnf5daemon-server".into()
    }
}

fn virtual_list_container(
    top_bar: &impl IsA<gtk::Widget>,
    list_view: &gtk::ListView,
    empty_status: &adw::StatusPage,
) -> (gtk::Box, adw::Clamp) {
    let top_clamp = adw::Clamp::builder()
        .maximum_size(820)
        .margin_top(16)
        .margin_start(18)
        .margin_end(18)
        .child(top_bar)
        .build();

    let scrolled = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .css_classes(["card"])
        .child(list_view)
        .build();
    let list_clamp = adw::Clamp::builder()
        .maximum_size(820)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .vexpand(true)
        .visible(false)
        .child(&scrolled)
        .build();

    let outer = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .build();
    outer.append(&top_clamp);
    outer.append(&list_clamp);
    outer.append(empty_status);

    (outer, list_clamp)
}

fn clear_listbox(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn populate_repos_list(
    list: &gtk::ListBox,
    repos: &[RepoInfo],
    state: &Rc<RefCell<UiState>>,
    send_cmd: &(impl Fn(AppCommand) -> bool + Clone + 'static),
) {
    clear_listbox(list);
    for repo in repos {
        let row = adw::SwitchRow::builder()
            .title(gtk::glib::markup_escape_text(&repo.name))
            .subtitle(gtk::glib::markup_escape_text(&repo.id))
            .active(repo.enabled)
            .build();

        let repo_id = repo.id.clone();
        let st_sw = state.clone();
        let send = send_cmd.clone();
        row.connect_active_notify(move |sw| {
            if !st_sw.borrow().actions_enabled() {
                return;
            }
            sw.set_sensitive(false);
            st_sw.borrow_mut().repo_toggle_in_flight = true;
            if !send(AppCommand::ToggleRepo {
                repo_id: repo_id.clone(),
                enable: sw.is_active(),
            }) {
                st_sw.borrow_mut().repo_toggle_in_flight = false;
                sw.set_sensitive(true);
            }
        });

        if repo.is_copr
            && let Some(slug) = crate::model::copr_slug_from_repo_id(&repo.id)
        {
            let remove_btn = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .tooltip_text("Remove COPR repository")
                .build();
            let st_rm = state.clone();
            let send_rm = send_cmd.clone();
            remove_btn.update_property(&[gtk::accessible::Property::Label(&format!(
                "Remove COPR repository {slug}"
            ))]);
            remove_btn.connect_clicked(move |btn| {
                if !st_rm.borrow().actions_enabled() {
                    return;
                }
                let dialog = adw::AlertDialog::builder()
                    .heading("Remove COPR Repository?")
                    .body(format!(
                        "{slug} will be removed. Packages already installed from it stay installed but will no longer receive updates."
                    ))
                    .build();
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("remove", "Remove");
                dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                let send = send_rm.clone();
                let slug = slug.clone();
                dialog.connect_response(Some("remove"), move |_, _| {
                    send(AppCommand::RemoveCopr { slug: slug.clone() });
                });
                dialog.present(Some(btn));
            });
            row.add_suffix(&remove_btn);
        }

        list.append(&row);
    }
}

fn enrich_initial_detail_pkg(st: &UiState, pkg: &Package) -> Package {
    let mut initial = pkg.clone();
    if let Some(inst) = st
        .installed
        .iter()
        .find(|i| i.name == pkg.name && (pkg.arch.is_empty() || i.arch == pkg.arch))
    {
        initial.is_installed = true;
        if initial.from_repo_id.is_empty() {
            initial.from_repo_id = inst.from_repo_id.clone();
        }
        if initial.reason.is_empty() {
            initial.reason = inst.reason.clone();
        }
    } else if st
        .updates
        .iter()
        .any(|u| u.name == pkg.name && (pkg.arch.is_empty() || u.arch == pkg.arch))
    {
        initial.is_installed = true;
    }
    initial
}

fn detail_view_state(st: &UiState, pkg: &Package, is_loading_details: bool) -> DetailViewState {
    let inst_pkg = st
        .installed
        .iter()
        .find(|i| i.name == pkg.name && (pkg.arch.is_empty() || i.arch == pkg.arch));
    let up_pkg = st
        .updates
        .iter()
        .find(|u| u.name == pkg.name && (pkg.arch.is_empty() || u.arch == pkg.arch));
    let installed_version = inst_pkg
        .map(Package::display_version)
        .or_else(|| pkg.is_installed.then(|| pkg.display_version()));
    let update_version = up_pkg.map(Package::display_version);
    DetailViewState {
        queue_mode: st.queue_mode,
        queued: st.queue.get(&pkg.name, &pkg.arch),
        has_update: up_pkg.is_some(),
        installed_version,
        update_version,
        is_loading_details,
        action_sensitive: st.actions_enabled(),
    }
}

fn collect_installed_versions<'a>(
    updates: &'a [Package],
    installed: &'a [Package],
) -> HashMap<(&'a str, &'a str), String> {
    let update_keys: HashSet<(&str, &str)> = updates
        .iter()
        .map(|u| (u.name.as_str(), u.arch.as_str()))
        .collect();
    let mut installed_versions = HashMap::with_capacity(update_keys.len());
    for inst in installed {
        let key = (inst.name.as_str(), inst.arch.as_str());
        if update_keys.contains(&key) {
            installed_versions.insert(key, inst.display_version());
        }
    }
    installed_versions
}

fn sync_store_presentation(store: &gtk::gio::ListStore, st: &UiState) {
    let action_sensitive = st.actions_enabled();
    for idx in 0..store.n_items() {
        if let Some(obj) = store.item(idx).and_downcast::<PackageRowObject>() {
            let queued = obj
                .pkg_key()
                .and_then(|(name, arch)| st.queue.get(&name, &arch));
            obj.update_presentation(st.queue_mode, queued, action_sensitive, st.compact_rows);
        }
    }
}

fn sync_updates_installed_versions(
    updates_store: &gtk::gio::ListStore,
    updates: &[Package],
    installed: &[Package],
) {
    let installed_versions = collect_installed_versions(updates, installed);
    for idx in 0..updates_store.n_items() {
        if let Some(obj) = updates_store.item(idx).and_downcast::<PackageRowObject>() {
            let old_ver = obj.pkg_key().and_then(|(name, arch)| {
                installed_versions
                    .get(&(name.as_str(), arch.as_str()))
                    .cloned()
            });
            obj.set_installed_version(old_ver);
        }
    }
}

fn connect_entry_to_list(entry: &gtk::SearchEntry, list_view: &gtk::ListView) {
    let lv_act = list_view.clone();
    entry.connect_activate(move |_| {
        focus_package_list_view(&lv_act);
    });
    let key_ctrl = gtk::EventControllerKey::new();
    let lv_key = list_view.clone();
    key_ctrl.connect_key_pressed(move |_, key, _, state| {
        if key == gtk::gdk::Key::Down && state.is_empty() {
            focus_package_list_view(&lv_key);
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
    entry.add_controller(key_ctrl);
}

fn collect_primary_installed_keys(installed: &[Package]) -> HashSet<(&str, &str)> {
    installed
        .iter()
        .filter(|p| p.is_primary_installed())
        .map(|p| (p.name.as_str(), p.arch.as_str()))
        .collect()
}

fn format_updates_summary(
    shown: usize,
    scope_total: usize,
    total: usize,
    main_only: bool,
    filter: &str,
) -> String {
    if !filter.trim().is_empty() {
        if main_only {
            format!("{shown} of {scope_total} main updates ({total} total)")
        } else {
            format!(
                "{shown} of {}",
                pluralize(total, "available update", "available updates")
            )
        }
    } else if main_only {
        format!(
            "{shown} main ({})",
            pluralize(total, "total update", "total updates")
        )
    } else {
        pluralize(total, "available update", "available updates")
    }
}

fn format_installed_summary(
    shown: usize,
    scope_total: usize,
    total_installed: usize,
    user_only: bool,
    filter: &str,
) -> String {
    let scope = if user_only {
        "user-installed"
    } else {
        "installed"
    };
    if !filter.trim().is_empty() {
        format!("{shown} of {scope_total} {scope}")
    } else if user_only {
        format!("{shown} user-installed ({total_installed} total)")
    } else {
        format!("{} installed", pluralize(shown, "package", "packages"))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        UiState, detail_view_state, enrich_initial_detail_pkg, format_installed_summary,
        format_updates_summary,
    };
    use crate::model::Package;

    fn pkg_stub(name: &str, version: &str, is_installed: bool) -> Package {
        Package {
            name: name.into(),
            epoch: "0".into(),
            version: version.into(),
            release: "1.fc43".into(),
            arch: "x86_64".into(),
            evr: format!("{version}-1.fc43"),
            nevra: format!("{name}-{version}-1.fc43.x86_64"),
            full_nevra: format!("{name}-0:{version}-1.fc43.x86_64"),
            repo_id: if is_installed { "@System" } else { "updates" }.into(),
            from_repo_id: if is_installed { "fedora" } else { "" }.into(),
            is_installed,
            install_size: 1024,
            download_size: 512,
            summary: "Test package".into(),
            description: String::new(),
            url: String::new(),
            license: "MIT".into(),
            reason: if is_installed { "user" } else { "" }.into(),
            vendor: String::new(),
            group: String::new(),
            requires: vec![],
            provides: vec![],
            files: vec![],
        }
    }

    #[test]
    fn enrich_initial_detail_preserves_installed_state_from_updates_tab() {
        let mut st = UiState::default();
        st.installed.push(pkg_stub("btop", "1.3.0", true));
        let update_row = pkg_stub("btop", "1.4.0", false);
        st.updates.push(update_row.clone());

        let enriched = enrich_initial_detail_pkg(&st, &update_row);
        assert!(enriched.is_installed);
        assert_eq!(enriched.reason, "user");
        assert_eq!(enriched.from_repo_id, "fedora");

        let view = detail_view_state(&st, &enriched, true);
        assert!(view.has_update);
        assert_eq!(view.installed_version.as_deref(), Some("1.3.0-1.fc43"));
        assert_eq!(view.update_version.as_deref(), Some("1.4.0-1.fc43"));
    }

    #[test]
    fn installed_summary_formats_user_all_and_filtered_counts() {
        assert_eq!(
            format_installed_summary(142, 142, 2140, true, ""),
            "142 user-installed (2140 total)"
        );
        assert_eq!(
            format_installed_summary(2140, 2140, 2140, false, ""),
            "2140 packages installed"
        );
        assert_eq!(
            format_installed_summary(12, 142, 2140, true, "gtk"),
            "12 of 142 user-installed"
        );
    }

    #[test]
    fn updates_summary_formats_all_and_filtered_counts() {
        assert_eq!(
            format_updates_summary(1, 1, 1, false, ""),
            "1 available update"
        );
        assert_eq!(
            format_updates_summary(15, 15, 15, false, ""),
            "15 available updates"
        );
        assert_eq!(
            format_updates_summary(3, 15, 15, false, "kernel"),
            "3 of 15 available updates"
        );
        assert_eq!(
            format_updates_summary(0, 1, 1, false, "zzz"),
            "0 of 1 available update"
        );
        assert_eq!(
            format_updates_summary(4, 4, 28, true, ""),
            "4 main (28 total updates)"
        );
        assert_eq!(
            format_updates_summary(2, 4, 28, true, "wine"),
            "2 of 4 main updates (28 total)"
        );
        assert_eq!(
            format_updates_summary(0, 0, 1, true, ""),
            "0 main (1 total update)"
        );
    }
}
