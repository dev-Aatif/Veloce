use crate::model::{CopyCommand, Package, QueueAction, format_bytes, package_copy_commands};
use adw::gtk;
use adw::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MAX_REQUIRES_SHOWN: usize = 100;
const MAX_FILES_SHOWN: usize = 150;

#[derive(Debug, Clone)]
pub struct DetailViewState {
    pub queue_mode: bool,
    pub queued: Option<QueueAction>,
    pub has_update: bool,
    pub installed_version: Option<String>,
    pub update_version: Option<String>,
    pub is_loading_details: bool,
    pub action_sensitive: bool,
}

#[derive(PartialEq, Eq)]
struct DetailIdentity {
    name: String,
    arch: String,
    is_installed: bool,
    version: String,
    repo_badge: String,
    license: String,
    url: String,
    install_size: u64,
    download_size: u64,
    reason: String,
    description_len: usize,
    requires_len: usize,
    files_len: usize,
}

#[derive(Clone)]
pub struct DetailPageHandle {
    pub page: adw::NavigationPage,
    title_label: gtk::Label,
    summary_label: gtk::Label,
    actions_box: gtk::Box,
    loading_group: adw::PreferencesGroup,
    body_box: gtk::Box,
    rendered_identity: Rc<RefCell<Option<DetailIdentity>>>,
}

impl DetailPageHandle {
    pub fn build(
        pkg: &Package,
        view: &DetailViewState,
        on_action: &Rc<dyn Fn(Package, QueueAction)>,
    ) -> Self {
        let header = adw::HeaderBar::new();

        let title_label = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["title-1"])
            .selectable(true)
            .build();
        let summary_label = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        let title_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        title_box.append(&title_label);
        title_box.append(&summary_label);

        let actions_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk::Align::Start)
            .build();

        // Title above actions so long names and several action buttons never squeeze each other
        // in narrow windows.
        let hero = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        hero.append(&title_box);
        hero.append(&actions_box);

        let loading_group = adw::PreferencesGroup::new();
        let loading_row = adw::ActionRow::builder()
            .title("Loading package details…")
            .build();
        let spinner = gtk::Spinner::builder()
            .spinning(true)
            .valign(gtk::Align::Center)
            .build();
        loading_row.add_suffix(&spinner);
        loading_group.add(&loading_row);

        let body_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .build();

        let content_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(18)
            .margin_bottom(24)
            .margin_start(18)
            .margin_end(18)
            .build();
        content_box.append(&hero);
        content_box.append(&loading_group);
        content_box.append(&body_box);

        let clamp = adw::Clamp::builder()
            .maximum_size(760)
            .child(&content_box)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .child(&clamp)
            .build();

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&scrolled));

        let page = adw::NavigationPage::builder()
            .title(&pkg.name)
            .tag("detail")
            .child(&toolbar)
            .build();

        let handle = Self {
            page,
            title_label,
            summary_label,
            actions_box,
            loading_group,
            body_box,
            rendered_identity: Rc::new(RefCell::new(None)),
        };
        handle.update(pkg, view, on_action);
        handle
    }

    pub fn update(
        &self,
        pkg: &Package,
        view: &DetailViewState,
        on_action: &Rc<dyn Fn(Package, QueueAction)>,
    ) {
        self.page.set_title(&pkg.name);
        self.title_label.set_label(&pkg.name);
        self.summary_label.set_label(if pkg.summary.is_empty() {
            "RPM Package"
        } else {
            &pkg.summary
        });
        self.loading_group.set_visible(view.is_loading_details);

        self.rebuild_actions(pkg, view, on_action);

        let display_ver = match (&view.installed_version, &view.update_version) {
            (Some(old), Some(new)) if view.has_update && old != new => format!("{old} → {new}"),
            _ => pkg.display_version(),
        };

        let new_identity = DetailIdentity {
            name: pkg.name.clone(),
            arch: pkg.arch.clone(),
            is_installed: pkg.is_installed,
            version: display_ver.clone(),
            repo_badge: pkg.repo_badge(),
            license: pkg.license.clone(),
            url: pkg.url.clone(),
            install_size: pkg.install_size,
            download_size: pkg.download_size,
            reason: pkg.reason.clone(),
            description_len: pkg.description.len(),
            requires_len: pkg.requires.len(),
            files_len: pkg.files.len(),
        };
        if self.rendered_identity.borrow().as_ref() == Some(&new_identity) {
            return;
        }
        *self.rendered_identity.borrow_mut() = Some(new_identity);

        while let Some(child) = self.body_box.first_child() {
            self.body_box.remove(&child);
        }

        // Metadata group
        let meta_group = adw::PreferencesGroup::builder()
            .title("Package Information")
            .build();
        meta_group.add(&info_row("Repository", &pkg.repo_badge()));
        meta_group.add(&info_row("Version", &display_ver));
        if !pkg.arch.is_empty() {
            meta_group.add(&info_row("Architecture", &pkg.arch));
        }
        if !pkg.license.is_empty() {
            meta_group.add(&info_row("License", &pkg.license));
        }
        if pkg.install_size > 0 {
            meta_group.add(&info_row("Installed Size", &format_bytes(pkg.install_size)));
        }
        if pkg.download_size > 0 {
            meta_group.add(&info_row("Download Size", &format_bytes(pkg.download_size)));
        }
        if pkg.is_installed && !pkg.reason.is_empty() {
            meta_group.add(&info_row("Install Reason", &pkg.reason));
        }
        if !pkg.url.is_empty() {
            if crate::model::is_safe_http_url(&pkg.url) {
                let url_row = adw::ActionRow::builder().title("Homepage").build();
                let link = gtk::LinkButton::builder()
                    .label(&pkg.url)
                    .uri(&pkg.url)
                    .valign(gtk::Align::Center)
                    .build();
                if let Some(lbl) = link.child().and_downcast::<gtk::Label>() {
                    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    lbl.set_max_width_chars(36);
                }
                url_row.add_suffix(&link);
                meta_group.add(&url_row);
            } else {
                meta_group.add(&info_row("Homepage", &pkg.url));
            }
        }
        self.body_box.append(&meta_group);

        // Description group
        if !pkg.description.is_empty() {
            let desc_group = adw::PreferencesGroup::builder()
                .title("Description")
                .build();
            let desc_label = gtk::Label::builder()
                .label(&pkg.description)
                .wrap(true)
                .xalign(0.0)
                .selectable(true)
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .build();
            let card = gtk::Box::builder().css_classes(["card"]).build();
            card.append(&desc_label);
            desc_group.add(&card);
            self.body_box.append(&desc_group);
        }

        // Dependencies & Files expanders (populated lazily on expand)
        if !pkg.requires.is_empty() || !pkg.files.is_empty() {
            let tech_group = adw::PreferencesGroup::builder()
                .title("Technical Details")
                .build();

            if !pkg.requires.is_empty() {
                tech_group.add(&lazy_expander_row(
                    "Dependencies",
                    pkg.requires.clone(),
                    MAX_REQUIRES_SHOWN,
                ));
            }
            if !pkg.files.is_empty() {
                tech_group.add(&lazy_expander_row(
                    "Files",
                    pkg.files.clone(),
                    MAX_FILES_SHOWN,
                ));
            }

            self.body_box.append(&tech_group);
        }

        // Copyable terminal commands (info, update check, install/remove, ...)
        let commands = package_copy_commands(pkg);
        if !commands.is_empty() {
            let cmd_group = adw::PreferencesGroup::builder()
                .title("Terminal Commands")
                .description("Copy a dnf5 command to run in a terminal.")
                .build();
            let expander = adw::ExpanderRow::builder()
                .title("Copy Command")
                .subtitle("Info, update check, install, remove and more")
                .build();
            for cmd in &commands {
                expander.add_row(&command_row(cmd));
            }
            cmd_group.add(&expander);
            self.body_box.append(&cmd_group);
        }
    }

    fn rebuild_actions(
        &self,
        pkg: &Package,
        view: &DetailViewState,
        on_action: &Rc<dyn Fn(Package, QueueAction)>,
    ) {
        while let Some(child) = self.actions_box.first_child() {
            self.actions_box.remove(&child);
        }

        if view.has_update {
            let (up_label, up_class) = if view.queue_mode {
                if view.queued == Some(QueueAction::Upgrade) {
                    ("Queued: Upgrade".to_string(), "accent")
                } else {
                    ("Queue Upgrade".to_string(), "suggested-action")
                }
            } else {
                ("Update".to_string(), "suggested-action")
            };
            let update_btn = gtk::Button::builder()
                .label(up_label)
                .sensitive(view.action_sensitive)
                .css_classes([up_class, "pill"])
                .build();
            let pkg_for_up = pkg.clone();
            let on_up = on_action.clone();
            update_btn.connect_clicked(move |_| {
                on_up(pkg_for_up.clone(), QueueAction::Upgrade);
            });
            self.actions_box.append(&update_btn);
        }

        // Only show Install/Remove when not looking at an un-installed update candidate row
        if pkg.is_installed || !view.has_update {
            let primary_action = if pkg.is_installed {
                QueueAction::Remove
            } else {
                QueueAction::Install
            };

            let (btn_label, btn_class) = if view.queue_mode {
                if view.queued == Some(primary_action) {
                    (format!("Queued: {}", primary_action.label()), "accent")
                } else {
                    (
                        format!("Queue {}", primary_action.label()),
                        "suggested-action",
                    )
                }
            } else if pkg.is_installed {
                ("Remove".to_string(), "destructive-action")
            } else {
                ("Install".to_string(), "suggested-action")
            };

            let action_btn = gtk::Button::builder()
                .label(btn_label)
                .sensitive(view.action_sensitive)
                .css_classes([btn_class, "pill"])
                .build();
            let pkg_clone = pkg.clone();
            let on_act = on_action.clone();
            action_btn.connect_clicked(move |_| {
                on_act(pkg_clone.clone(), primary_action);
            });
            self.actions_box.append(&action_btn);
        }
    }
}

/// One expander row per command: shows the exact command and copies it on click.
fn command_row(cmd: &CopyCommand) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(cmd.label)
        .subtitle(gtk::glib::markup_escape_text(&cmd.command))
        .subtitle_lines(0)
        .build();
    let copy_btn = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .tooltip_text("Copy command")
        .build();
    copy_btn.update_property(&[gtk::accessible::Property::Label(&format!(
        "Copy command: {}",
        cmd.label
    ))]);
    let command = cmd.command.clone();
    copy_btn.connect_clicked(move |btn| copy_to_clipboard(btn, &command));
    row.add_suffix(&copy_btn);
    row.set_activatable_widget(Some(&copy_btn));
    row
}

fn copy_to_clipboard(widget: &impl IsA<gtk::Widget>, text: &str) {
    widget.clipboard().set_text(text);
    if let Some(overlay) = widget
        .ancestor(adw::ToastOverlay::static_type())
        .and_downcast::<adw::ToastOverlay>()
    {
        let toast = adw::Toast::new("Command copied");
        toast.set_timeout(2);
        overlay.add_toast(toast);
    }
}

fn lazy_expander_row(title: &str, items: Vec<String>, limit: usize) -> adw::ExpanderRow {
    let total = items.len();
    let exp = adw::ExpanderRow::builder()
        .title(format!("{title} ({total})"))
        .build();
    let populated = Rc::new(Cell::new(false));
    exp.connect_expanded_notify(move |row| {
        if row.is_expanded() && !populated.get() {
            populated.set(true);
            for item in items.iter().take(limit) {
                row.add_row(
                    &adw::ActionRow::builder()
                        .title(gtk::glib::markup_escape_text(item))
                        .build(),
                );
            }
            if total > limit {
                let note = format!("Showing first {limit} of {total} entries");
                let note_row = adw::ActionRow::builder()
                    .title(gtk::glib::markup_escape_text(&note))
                    .build();
                note_row.add_css_class("dim-label");
                row.add_row(&note_row);
            }
        }
    });
    exp
}

fn info_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).build();
    let label = gtk::Label::builder()
        .label(value)
        .css_classes(["dim-label"])
        .wrap(true)
        .xalign(1.0)
        .selectable(true)
        .valign(gtk::Align::Center)
        .build();
    row.add_suffix(&label);
    row
}
