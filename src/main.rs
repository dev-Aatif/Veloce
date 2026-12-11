mod backend;
mod dbus;
mod model;
mod notifier;
mod ui;
#[cfg(feature = "self-update")]
mod updater;

use adw::prelude::*;
use tracing_subscriber::EnvFilter;

const APP_ID: &str = "io.github.veloce.App";

fn main() -> gtk::glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("veloce=info")),
        )
        .init();

    let (cmd_tx, cmd_rx) = async_channel::bounded(64);
    let (evt_tx, evt_rx) = async_channel::unbounded();

    backend::spawn_backend(cmd_rx, evt_tx);

    let app = adw::Application::builder().application_id(APP_ID).build();

    let evt_rx_cell = std::cell::RefCell::new(Some(evt_rx));
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        if let Some(rx) = evt_rx_cell.borrow_mut().take() {
            ui::build_window(app, cmd_tx.clone(), rx);
        }
    });

    app.run()
}
