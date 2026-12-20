#![deny(unsafe_code)]

mod app;
mod modals;
mod onboarding;
mod right_panel;
mod runtime;
mod sidebar;
mod state;
mod text_input;
mod theme;
mod timeline;
mod views;

use std::path::PathBuf;

use buzz_app_core::identity::{identity_file_path, IdentityStore};
use buzz_app_core::local_relay::{self, LocalRelayConfig};
use buzz_app_core::workspace::{workspace_store_path, WorkspaceConfig};
use clap::Parser;
use gpui::{prelude::*, px, size, App, Bounds, WindowBounds, WindowOptions};
use gpui_platform::application;
use nostr::Keys;

use crate::app::{bind_desktop_keys, BuzzDesktop, DesktopBootstrap, QuitApp};
use crate::text_input::bind_input_keys;

#[derive(Debug, Parser)]
#[command(
    name = "buzz-desktop",
    about = "Native GPUI desktop client for Buzz backed by buzz-app-core"
)]
struct Args {
    /// Relay HTTP URL. Defaults to BUZZ_RELAY_URL or localhost.
    #[arg(long, env = "BUZZ_RELAY_URL", default_value = "http://localhost:3000")]
    relay: String,

    /// Nostr private key for direct relay access. Defaults to BUZZ_PRIVATE_KEY.
    #[arg(long, env = "BUZZ_PRIVATE_KEY")]
    private_key: Option<String>,

    /// NIP-OA auth tag JSON forwarded to the relay client.
    #[arg(long, env = "BUZZ_AUTH_TAG")]
    auth_tag: Option<String>,

    /// Seconds between non-blocking safety refreshes. 0 disables polling.
    #[arg(long, env = "BUZZ_TUI_REFRESH_INTERVAL", default_value_t = 60)]
    refresh_interval: u64,

    /// Path to the shared workspace list.
    #[arg(long, env = "BUZZ_TUI_WORKSPACES")]
    workspace_store: Option<String>,

    /// Path to the fallback identity file when the OS keyring is unavailable.
    #[arg(long, env = "BUZZ_TUI_IDENTITY_FILE")]
    identity_file: Option<String>,

    /// Disable persistent local-first Nostr reads and use the upstream relay directly.
    #[arg(long)]
    no_local_relay: bool,

    /// Root directory for identity- and relay-isolated local relay databases.
    #[arg(long, env = "BUZZ_TUI_LOCAL_RELAY_DIR")]
    local_relay_dir: Option<PathBuf>,
}

fn install_default_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

fn main() -> anyhow::Result<()> {
    install_default_crypto_provider();
    let args = Args::parse();

    let mut local_relay_config = LocalRelayConfig::platform_default();
    local_relay_config.enabled = !args.no_local_relay;
    if let Some(path) = args.local_relay_dir.clone() {
        local_relay_config.root = path;
    }
    local_relay::configure(local_relay_config);

    let identity_store = IdentityStore::new(identity_file_path(args.identity_file.as_deref()));
    let private_key = match args.private_key {
        Some(private_key) => {
            Keys::parse(&private_key)
                .map_err(|error| anyhow::anyhow!("invalid BUZZ_PRIVATE_KEY: {error}"))?;
            Some(private_key)
        }
        None => identity_store
            .load()?
            .filter(|private_key| Keys::parse(private_key).is_ok()),
    };

    let store_path = workspace_store_path(args.workspace_store.as_deref());
    let workspace_config = WorkspaceConfig::load_or_default(&store_path, &args.relay)
        .unwrap_or_else(|error| {
            eprintln!("{error}");
            WorkspaceConfig::with_default(&args.relay)
        });

    let bootstrap = DesktopBootstrap {
        default_relay: args.relay,
        private_key,
        auth_tag: args.auth_tag,
        refresh_interval: args.refresh_interval,
        identity_store,
        workspace_store_path: store_path,
        workspace_config,
    };

    application().run(move |cx: &mut App| {
        bind_input_keys(cx);
        bind_desktop_keys(cx);
        cx.on_action(|_: &QuitApp, cx| cx.quit());

        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        let bootstrap = bootstrap;
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| {
                    BuzzDesktop::new(bootstrap, cx).expect("failed to initialize BuzzDesktop")
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shared_cli_flags_and_defaults() {
        let args = Args::parse_from([
            "buzz-desktop",
            "--relay",
            "https://relay.example",
            "--no-local-relay",
            "--refresh-interval",
            "15",
        ]);
        assert_eq!(args.relay, "https://relay.example");
        assert!(args.no_local_relay);
        assert_eq!(args.refresh_interval, 15);
    }

    #[test]
    fn validates_nostr_private_keys() {
        let generated = Keys::generate();
        let hex = generated.secret_key().to_secret_hex();
        assert_eq!(BuzzDesktop::validate_private_key(&hex).unwrap(), hex);
        assert!(BuzzDesktop::validate_private_key("not-a-valid-key").is_err());
    }
}
