use crate::model::{TransactionPreview, format_bytes, format_signed_bytes};
use adw::gtk;
use adw::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionDialogAction {
    Apply,
    RetryAllowErasing,
    Cancel,
}

pub fn show_transaction_preview_dialog(
    parent: &adw::ApplicationWindow,
    preview: &TransactionPreview,
    on_action: impl Fn(TransactionDialogAction) + 'static,
) {
    let heading = if preview.has_errors {
        "Cannot Resolve Transaction"
    } else {
        "Confirm Package Changes"
    };

    let body = if preview.has_errors && !preview.allow_erasing {
        "DNF5 reported dependency conflicts. Retrying may remove conflicting installed packages.".to_string()
    } else if preview.has_errors {
        "DNF5 reported dependency conflicts that prevent applying these changes.".to_string()
    } else {
        format!(
            "{}\nDownload: {} · Disk change: {}",
            preview.action_summary(),
            format_bytes(preview.total_download_bytes),
            format_signed_bytes(preview.net_install_delta_bytes),
        )
    };

    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();

    if preview.has_errors {
        if preview.problems.is_empty() {
            let row = adw::ActionRow::builder()
                .title("Dependency resolution failed without additional details.")
                .build();
            list.append(&row);
        } else {
            for prob in &preview.problems {
                let row = adw::ActionRow::builder()
                    .title(gtk::glib::markup_escape_text(prob))
                    .build();
                list.append(&row);
            }
        }
    } else {
        for prob in &preview.problems {
            let row = adw::ActionRow::builder()
                .title(gtk::glib::markup_escape_text(prob))
                .build();
            row.add_css_class("warning");
            let icon = gtk::Image::builder()
                .icon_name("dialog-warning-symbolic")
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            row.add_prefix(&icon);
            list.append(&row);
        }

        // Show actual removals first so destructive changes are never hidden below the fold;
        // place superseded "Replaced" old versions at the end with neutral styling.
        let mut items: Vec<_> = preview.items.iter().collect();
        items.sort_by_key(|item| match item.action.as_str() {
            "Remove" => 0,
            "Replaced" => 2,
            _ => 1,
        });
        for item in items {
            let subtitle = if item.reason.is_empty() {
                format!(
                    "{} · {} · {} · {}",
                    item.action, item.evr, item.arch, item.repo_id
                )
            } else {
                format!(
                    "{} ({}) · {} · {} · {}",
                    item.action, item.reason, item.evr, item.arch, item.repo_id
                )
            };
            let row = adw::ActionRow::builder()
                .title(gtk::glib::markup_escape_text(&item.name))
                .subtitle(gtk::glib::markup_escape_text(&subtitle))
                .build();
            let icon_name = match item.action.as_str() {
                "Remove" => {
                    row.add_css_class("error");
                    "user-trash-symbolic"
                }
                "Replaced" => {
                    row.add_css_class("dim-label");
                    "view-refresh-symbolic"
                }
                "Upgrade" => "software-update-available-symbolic",
                "Downgrade" | "Reinstall" => "view-refresh-symbolic",
                _ => "list-add-symbolic",
            };
            let icon = gtk::Image::builder()
                .icon_name(icon_name)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            row.add_prefix(&icon);
            if item.download_size > 0 {
                let size_lbl = gtk::Label::builder()
                    .label(format_bytes(item.download_size))
                    .css_classes(["caption", "numeric", "dim-label"])
                    .valign(gtk::Align::Center)
                    .build();
                row.add_suffix(&size_lbl);
            }
            list.append(&row);
        }
    }

    let scrolled = gtk::ScrolledWindow::builder()
        .min_content_height(140)
        .max_content_height(320)
        .propagate_natural_height(true)
        .child(&list)
        .build();
    if !preview.problems.is_empty() {
        let details = preview.problems.join("\n");
        let copy_label = if preview.has_errors {
            "Copy Conflict Details"
        } else {
            "Copy Warnings"
        };
        let copy_btn = gtk::Button::builder()
            .label(copy_label)
            .css_classes(["flat"])
            .halign(gtk::Align::End)
            .build();
        copy_btn.connect_clicked(move |btn| {
            btn.clipboard().set_text(&details);
            btn.set_label("Copied");
        });
        let extra_box = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        extra_box.append(&scrolled);
        extra_box.append(&copy_btn);
        dialog.set_extra_child(Some(&extra_box));
    } else {
        dialog.set_extra_child(Some(&scrolled));
    }

    dialog.add_response("cancel", "Cancel");
    if preview.has_errors && !preview.allow_erasing {
        dialog.add_response("retry_erasing", "Retry and Remove Conflicts");
        dialog.set_response_appearance("retry_erasing", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
    } else if !preview.has_errors && !preview.items.is_empty() {
        let removal_only = preview.items.iter().any(|i| i.action == "Remove")
            && preview
                .items
                .iter()
                .all(|i| i.action == "Remove" || i.action == "Replaced");
        dialog.add_response("apply", "Apply");
        if removal_only {
            dialog.set_response_appearance("apply", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
        } else {
            dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("apply"));
        }
    } else {
        dialog.set_default_response(Some("cancel"));
    }
    dialog.set_close_response("cancel");

    dialog.connect_response(None, move |_, response| {
        let action = match response {
            "apply" => TransactionDialogAction::Apply,
            "retry_erasing" => TransactionDialogAction::RetryAllowErasing,
            _ => TransactionDialogAction::Cancel,
        };
        on_action(action);
    });

    dialog.present(Some(parent));
}
