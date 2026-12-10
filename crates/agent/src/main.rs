//! lockdown-agent: the desktop agent for macOS and Windows (`docs/v2/clients.md`).
//!
//! Threads: the UI (Slint's event loop, the tray and every window), `hub`
//! (the one WebSocket to the hub), `signals` (idle and lock, every 30 s)
//! and `streamdeck` (the local socket for the plugin). Windows exist only
//! while something is on screen (`desktop-agent.md` § How it stays light).

#![cfg_attr(windows, windows_subsystem = "windows")]
// Development builds on other systems have no tray or sound.
#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]

mod app;
mod deck;
mod fmt;
mod icon;
mod net;
mod platform;
mod settings;
mod signals;
mod signin;
mod sound;
mod startup;
mod token;
mod tray;
mod ui;

use lockdown_protocol::AgentMessage;

fn main() -> anyhow::Result<()> {
    log_to_file();
    tracing::info!("lockdown-agent {} starting", env!("CARGO_PKG_VERSION"));
    let settings = settings::Settings::load();

    let mut event_loop = slint::winit_030::winit::event_loop::EventLoop::<
        slint::winit_030::SlintEvent,
    >::with_user_event();
    platform::configure_event_loop(&mut event_loop);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_event_loop_builder(event_loop)
        .select()?;

    let deck = deck::start(|c| {
        let _ = slint::invoke_from_event_loop(move || app::with_app(move |a| a.on_deck(c)));
    });
    let net = net::spawn(deck.clients(), |ev| {
        let _ = slint::invoke_from_event_loop(move || app::with_app(move |a| a.on_net(ev)));
    });
    let (presence_tx, wake_tx) = (net.clone(), net.clone());
    signals::spawn(
        move |p| {
            let _ = presence_tx.send(net::Cmd::Send(AgentMessage::Presence { presence: p }));
        },
        move || {
            let _ = wake_tx.send(net::Cmd::Woke);
        },
    );

    // The tray needs the event loop running (macOS), so start inside it.
    let app = app::App::new(settings, net, deck);
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        app::init(app);
    });
    slint::run_event_loop_until_quit()?;
    Ok(())
}

/// Logs go to `agent.log` in the config directory (there's no console on
/// Windows). `LOCKDOWN_LOG=debug` for more.
fn log_to_file() {
    let dir = settings::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(file) = std::fs::File::create(dir.join("agent.log")) else {
        return;
    };
    let level = std::env::var("LOCKDOWN_LOG")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(tracing::Level::INFO);
    tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_max_level(level)
        .init();
}
