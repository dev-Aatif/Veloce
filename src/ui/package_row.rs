use crate::model::{Package, QueueAction};
use adw::gtk;
use adw::prelude::*;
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

        let (btn_label, btn_css) = if queue_mode {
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
        };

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
        let on_act = on_action.clone();
        action_btn.connect_clicked(move |_| {
            if let Some(li) = item_weak.upgrade()
                && let Some(item_obj) = li.item()
                && let Some(boxed) = item_obj.downcast_ref::<gtk::glib::BoxedAnyObject>()
            {
                let entry = boxed.borrow::<PackageRowEntry>();
                on_act(entry.pkg.clone(), entry.action);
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

    factory.connect_bind(move |_, obj| {
        let Some(list_item) = obj.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(item_obj) = list_item.item() else {
            return;
        };
        let Some(boxed) = item_obj.downcast_ref::<gtk::glib::BoxedAnyObject>() else {
            return;
        };
        let entry = boxed.borrow::<PackageRowEntry>();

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
    });

    let list_view = gtk::ListView::builder()
        .model(&selection)
        .factory(&factory)
        .single_click_activate(true)
        .show_separators(true)
        .build();

    list_view.connect_activate(move |lv, pos| {
        if let Some(model) = lv.model()
            && let Some(item_obj) = model.item(pos)
            && let Some(boxed) = item_obj.downcast_ref::<gtk::glib::BoxedAnyObject>()
        {
            let entry = boxed.borrow::<PackageRowEntry>();
            on_open(entry.pkg.clone());
        }
    });

    list_view
}
