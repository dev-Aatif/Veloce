use crate::model::{Package, QueueAction};
use adw::gtk;
use adw::prelude::*;
use adw::subclass::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct PackageRowEntry {
    pub pkg: Package,
    pub installed_version: Option<String>,
    pub action: QueueAction,
    pub btn_label: String,
    pub btn_css: &'static str,
    pub action_sensitive: bool,
    pub compact: bool,
}

fn compute_button_style(
    action: QueueAction,
    queue_mode: bool,
    queued: Option<QueueAction>,
) -> (String, &'static str) {
    if queue_mode {
        if let Some(q) = queued {
            (format!("Queued: {}", q.label()), "accent")
        } else {
            (format!("Queue {}", action.label()), "flat")
        }
    } else {
        match action {
            QueueAction::Install => ("Install".to_string(), "suggested-action"),
            QueueAction::Upgrade => ("Update".to_string(), "suggested-action"),
            QueueAction::Remove => ("Remove".to_string(), "destructive-action"),
        }
    }
}

impl PackageRowEntry {
    pub fn new(
        pkg: Package,
        is_update_row: bool,
        installed_version: Option<String>,
        queue_mode: bool,
        queued: Option<QueueAction>,
        action_sensitive: bool,
        compact: bool,
    ) -> Self {
        let action = if is_update_row {
            QueueAction::Upgrade
        } else if pkg.is_installed {
            QueueAction::Remove
        } else {
            QueueAction::Install
        };

        let (btn_label, btn_css) = compute_button_style(action, queue_mode, queued);

        Self {
            pkg,
            installed_version,
            action,
            btn_label,
            btn_css,
            action_sensitive,
            compact,
        }
    }

    /// Updates presentation fields in place; returns `true` when any bound widget property changed.
    pub fn update_presentation(
        &mut self,
        queue_mode: bool,
        queued: Option<QueueAction>,
        action_sensitive: bool,
        compact: bool,
    ) -> bool {
        let (btn_label, btn_css) = compute_button_style(self.action, queue_mode, queued);
        let changed = self.btn_label != btn_label
            || self.btn_css != btn_css
            || self.action_sensitive != action_sensitive
            || self.compact != compact;
        if changed {
            self.btn_label = btn_label;
            self.btn_css = btn_css;
            self.action_sensitive = action_sensitive;
            self.compact = compact;
        }
        changed
    }

    /// Updates the displayed old installed version (e.g. when `InstalledLoaded` arrives);
    /// returns `true` if it changed.
    pub fn set_installed_version(&mut self, installed_version: Option<String>) -> bool {
        if self.installed_version != installed_version {
            self.installed_version = installed_version;
            true
        } else {
            false
        }
    }
}

mod imp {
    use super::PackageRowEntry;
    use adw::gtk::glib;
    use adw::gtk::glib::subclass::Signal;
    use adw::subclass::prelude::*;
    use std::cell::RefCell;
    use std::sync::OnceLock;

    #[derive(Default)]
    pub struct PackageRowObject {
        pub entry: RefCell<Option<PackageRowEntry>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PackageRowObject {
        const NAME: &'static str = "VelocePackageRowObject";
        type Type = super::PackageRowObject;
    }

    impl ObjectImpl for PackageRowObject {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("updated").build()])
        }
    }
}

gtk::glib::wrapper! {
    pub struct PackageRowObject(ObjectSubclass<imp::PackageRowObject>);
}

impl PackageRowObject {
    pub fn new(entry: PackageRowEntry) -> Self {
        let obj: Self = gtk::glib::Object::new();
        *obj.imp().entry.borrow_mut() = Some(entry);
        obj
    }

    pub fn with_entry<R>(&self, f: impl FnOnce(&PackageRowEntry) -> R) -> Option<R> {
        self.imp().entry.borrow().as_ref().map(f)
    }

    pub fn pkg(&self) -> Option<Package> {
        self.with_entry(|e| e.pkg.clone())
    }

    pub fn pkg_and_action(&self) -> Option<(Package, QueueAction)> {
        self.with_entry(|e| (e.pkg.clone(), e.action))
    }

    pub fn pkg_key(&self) -> Option<(String, String)> {
        self.with_entry(|e| (e.pkg.name.clone(), e.pkg.arch.clone()))
    }

    pub fn update_presentation(
        &self,
        queue_mode: bool,
        queued: Option<QueueAction>,
        action_sensitive: bool,
        compact: bool,
    ) {
        let changed = {
            let mut guard = self.imp().entry.borrow_mut();
            let Some(entry) = guard.as_mut() else {
                return;
            };
            entry.update_presentation(queue_mode, queued, action_sensitive, compact)
        };
        if changed {
            self.emit_by_name::<()>("updated", &[]);
        }
    }

    pub fn set_installed_version(&self, installed_version: Option<String>) {
        let changed = {
            let mut guard = self.imp().entry.borrow_mut();
            let Some(entry) = guard.as_mut() else {
                return;
            };
            entry.set_installed_version(installed_version)
        };
        if changed {
            self.emit_by_name::<()>("updated", &[]);
        }
    }
}

fn bind_row_widgets(list_item: &gtk::ListItem, entry: &PackageRowEntry) {
    let Some(row_box) = list_item.child().and_downcast::<gtk::Box>() else {
        return;
    };
    let Some(left_box) = row_box.first_child().and_downcast::<gtk::Box>() else {
        return;
    };
    let Some(right_box) = row_box.last_child().and_downcast::<gtk::Box>() else {
        return;
    };

    if let Some(title) = left_box.first_child().and_downcast::<gtk::Label>() {
        title.set_label(&entry.pkg.name);
    }
    if let Some(subtitle) = left_box.last_child().and_downcast::<gtk::Label>() {
        subtitle.set_label(if entry.pkg.summary.is_empty() {
            "No summary available"
        } else {
            &entry.pkg.summary
        });
    }

    let Some(repo_label) = right_box.first_child().and_downcast::<gtk::Label>() else {
        return;
    };
    repo_label.set_visible(!entry.compact);
    repo_label.set_label(&entry.pkg.repo_badge());

    let Some(arch_label) = repo_label.next_sibling().and_downcast::<gtk::Label>() else {
        return;
    };
    arch_label.set_visible(!entry.pkg.arch.is_empty());
    arch_label.set_label(&entry.pkg.arch);

    let Some(ver_label) = arch_label.next_sibling().and_downcast::<gtk::Label>() else {
        return;
    };
    let new_ver = entry.pkg.display_version();
    let ver_text = match (&entry.installed_version, new_ver.is_empty()) {
        (Some(old), false) if old != &new_ver => format!("{old} → {new_ver}"),
        _ => new_ver,
    };
    ver_label.set_visible(!entry.compact && !ver_text.is_empty());
    ver_label.set_label(&ver_text);

    if let Some(action_btn) = ver_label.next_sibling().and_downcast::<gtk::Button>() {
        action_btn.set_label(&entry.btn_label);
        action_btn.set_css_classes(&[entry.btn_css]);
        action_btn.set_sensitive(entry.action_sensitive);
        let accessible_desc = format!("{} {}", entry.action.label(), entry.pkg.name);
        action_btn.set_tooltip_text(Some(&accessible_desc));
        action_btn.update_property(&[gtk::accessible::Property::Label(&accessible_desc)]);
    }
}

pub fn create_package_list_view(
    store: &gtk::gio::ListStore,
    on_open: impl Fn(Package) + 'static,
    on_action: impl Fn(Package, QueueAction) + 'static,
) -> gtk::ListView {
    let selection = gtk::NoSelection::new(Some(store.clone()));
    let factory = gtk::SignalListItemFactory::new();

    let on_action = Rc::new(on_action);
    let on_open = Rc::new(on_open);
    let size_group = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let bindings: Rc<
        RefCell<HashMap<gtk::ListItem, (PackageRowObject, gtk::glib::SignalHandlerId)>>,
    > = Rc::new(RefCell::new(HashMap::new()));

    let on_action_setup = on_action.clone();
    factory.connect_setup(move |_, obj| {
        let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
            return;
        };

        let title_label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let subtitle_label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["caption", "dim-label"])
            .build();
        let left_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        left_box.append(&title_label);
        left_box.append(&subtitle_label);

        let repo_label = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(22)
            .valign(gtk::Align::Center)
            .build();
        let arch_label = gtk::Label::builder()
            .css_classes(["caption", "dim-label"])
            .max_width_chars(10)
            .valign(gtk::Align::Center)
            .build();
        let ver_label = gtk::Label::builder()
            .css_classes(["caption", "numeric", "dim-label"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(34)
            .valign(gtk::Align::Center)
            .build();
        let action_btn = gtk::Button::builder()
            .valign(gtk::Align::Center)
            .margin_start(4)
            .build();
        size_group.add_widget(&action_btn);

        let chevron = gtk::Image::builder()
            .icon_name("go-next-symbolic")
            .css_classes(["dim-label"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();

        let item_weak = list_item.downgrade();
        let on_act = on_action_setup.clone();
        action_btn.connect_clicked(move |_| {
            if let Some(li) = item_weak.upgrade()
                && let Some(item_obj) = li.item()
                && let Some(row_obj) = item_obj.downcast_ref::<PackageRowObject>()
                && let Some((pkg, action)) = row_obj.pkg_and_action()
            {
                on_act(pkg, action);
            }
        });

        let right_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .valign(gtk::Align::Center)
            .build();
        right_box.append(&repo_label);
        right_box.append(&arch_label);
        right_box.append(&ver_label);
        right_box.append(&action_btn);
        right_box.append(&chevron);

        let row_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(14)
            .margin_end(14)
            .build();
        row_box.append(&left_box);
        row_box.append(&right_box);

        list_item.set_child(Some(&row_box));
    });

    {
        let bindings = bindings.clone();
        factory.connect_bind(move |_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(item_obj) = list_item.item() else {
                return;
            };
            let Some(row_obj) = item_obj.downcast_ref::<PackageRowObject>() else {
                return;
            };

            row_obj.with_entry(|entry| bind_row_widgets(list_item, entry));

            if let Some((old_obj, old_id)) = bindings.borrow_mut().remove(list_item) {
                old_obj.disconnect(old_id);
            }

            let li_weak = list_item.downgrade();
            let handler_id = row_obj.connect_local("updated", false, move |args| {
                if let Some(li) = li_weak.upgrade()
                    && let Ok(obj) = args[0].get::<PackageRowObject>()
                {
                    obj.with_entry(|entry| bind_row_widgets(&li, entry));
                }
                None
            });
            bindings
                .borrow_mut()
                .insert(list_item.clone(), (row_obj.clone(), handler_id));
        });
    }

    {
        let bindings = bindings.clone();
        factory.connect_unbind(move |_, obj| {
            let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            if let Some((old_obj, old_id)) = bindings.borrow_mut().remove(list_item) {
                old_obj.disconnect(old_id);
            }
        });
    }

    let list_view = gtk::ListView::builder()
        .model(&selection)
        .factory(&factory)
        .single_click_activate(true)
        .show_separators(true)
        .build();

    let key_controller = gtk::EventControllerKey::new();
    key_controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let store_ref = store.clone();
        let bindings_ref = bindings.clone();
        let lv_weak = list_view.downgrade();
        let on_act = on_action.clone();
        key_controller.connect_key_pressed(move |_, key, _, state| {
            if state.contains(gtk::gdk::ModifierType::CONTROL_MASK)
                || state.contains(gtk::gdk::ModifierType::ALT_MASK)
            {
                return gtk::glib::Propagation::Proceed;
            }
            let n_items = store_ref.n_items();
            if n_items == 0 {
                return gtk::glib::Propagation::Proceed;
            }
            let Some(lv) = lv_weak.upgrade() else {
                return gtk::glib::Propagation::Proceed;
            };
            let focused_pos = bindings_ref.borrow().keys().find_map(|list_item| {
                let row_widget = list_item.child().and_then(|c| c.parent())?;
                if row_widget.is_focus() || row_widget.focus_child().is_some() {
                    let pos = list_item.position();
                    (pos != gtk::INVALID_LIST_POSITION).then_some(pos)
                } else {
                    None
                }
            });
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);

            let focus_row = |pos: u32| {
                lv.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
            };
            let trigger_pos = |pos: u32| {
                if let Some(row_obj) = store_ref.item(pos).and_downcast::<PackageRowObject>()
                    && let Some((pkg, action)) = row_obj.pkg_and_action()
                {
                    on_act(pkg, action);
                }
            };

            match key {
                gtk::gdk::Key::space | gtk::gdk::Key::x | gtk::gdk::Key::X if !shift => {
                    if key == gtk::gdk::Key::space
                        && lv
                            .root()
                            .and_then(|r| r.focus())
                            .is_some_and(|w| w.is::<gtk::Button>())
                    {
                        return gtk::glib::Propagation::Proceed;
                    }
                    let pos = focused_pos.unwrap_or_else(|| {
                        focus_row(0);
                        0
                    });
                    trigger_pos(pos);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Down if shift => {
                    match focused_pos {
                        None => {
                            focus_row(0);
                            trigger_pos(0);
                        }
                        Some(cur) => {
                            trigger_pos(cur);
                            if cur + 1 < n_items {
                                focus_row(cur + 1);
                            }
                        }
                    }
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Up if shift => {
                    match focused_pos {
                        None => {
                            let last = n_items - 1;
                            focus_row(last);
                            trigger_pos(last);
                        }
                        Some(cur) => {
                            trigger_pos(cur);
                            if cur > 0 {
                                focus_row(cur - 1);
                            }
                        }
                    }
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::j if !shift => {
                    let next = focused_pos.map_or(0, |cur| (cur + 1).min(n_items - 1));
                    focus_row(next);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::k if !shift => {
                    let prev = focused_pos.map_or(0, |cur| cur.saturating_sub(1));
                    focus_row(prev);
                    gtk::glib::Propagation::Stop
                }
                _ => gtk::glib::Propagation::Proceed,
            }
        });
    }
    list_view.add_controller(key_controller);

    list_view.connect_activate(move |lv, pos| {
        if let Some(model) = lv.model()
            && let Some(item_obj) = model.item(pos)
            && let Some(row_obj) = item_obj.downcast_ref::<PackageRowObject>()
            && let Some(pkg) = row_obj.pkg()
        {
            on_open(pkg);
        }
    });

    list_view
}

pub fn focus_package_list_view(list_view: &gtk::ListView) {
    if list_view.model().is_some_and(|m| m.n_items() > 0) {
        list_view.grab_focus();
        list_view.scroll_to(0, gtk::ListScrollFlags::FOCUS, None);
    }
}

#[cfg(test)]
mod tests {
    use super::PackageRowEntry;
    use crate::model::{Package, QueueAction};

    fn test_pkg(is_installed: bool) -> Package {
        Package {
            name: "btop".into(),
            epoch: "0".into(),
            version: "1.4.0".into(),
            release: "1.fc43".into(),
            arch: "x86_64".into(),
            evr: "1.4.0-1.fc43".into(),
            nevra: "btop-1.4.0-1.fc43.x86_64".into(),
            full_nevra: "btop-0:1.4.0-1.fc43.x86_64".into(),
            repo_id: "updates".into(),
            from_repo_id: "fedora".into(),
            is_installed,
            install_size: 2048,
            download_size: 1024,
            summary: "Resource monitor".into(),
            description: String::new(),
            url: String::new(),
            license: "Apache-2.0".into(),
            reason: "user".into(),
            vendor: String::new(),
            group: String::new(),
            requires: vec![],
            provides: vec![],
            files: vec![],
        }
    }

    #[test]
    fn updates_presentation_in_place_only_when_visual_fields_change() {
        let mut entry = PackageRowEntry::new(
            test_pkg(false),
            true,
            Some("1.3.0-1.fc43".into()),
            true,
            None,
            true,
            false,
        );
        assert_eq!(entry.action, QueueAction::Upgrade);
        assert_eq!(entry.btn_label, "Queue Upgrade");
        assert_eq!(entry.btn_css, "flat");

        // Identical state reports no change.
        assert!(!entry.update_presentation(true, None, true, false));

        // Toggling queued state changes label/css in place without rebuilding the entry.
        assert!(entry.update_presentation(true, Some(QueueAction::Upgrade), true, false));
        assert_eq!(entry.btn_label, "Queued: Upgrade");
        assert_eq!(entry.btn_css, "accent");

        // Updating installed_version reports change only when different.
        assert!(!entry.set_installed_version(Some("1.3.0-1.fc43".into())));
        assert!(entry.set_installed_version(Some("1.3.1-1.fc43".into())));
    }
}
