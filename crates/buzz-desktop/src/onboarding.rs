use std::path::PathBuf;

use buzz_app_core::identity::{IdentityStorage, IdentityStore};
use buzz_app_core::workspace::{TuiWorkspace, WorkspaceConfig};
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Entity, EventEmitter, MouseButton, Subscription,
    Window,
};
use nostr::{Keys, ToBech32};

use crate::text_input::{TextInput, TextInputEvent};
use crate::theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OnboardingMode {
    Generate,
    Import,
}

#[derive(Clone, Debug)]
pub struct OnboardingCompleted {
    pub private_key: String,
    pub relay_url: String,
    pub warning: Option<String>,
}

pub struct OnboardingView {
    mode: OnboardingMode,
    relay_input: Entity<TextInput>,
    import_input: Entity<TextInput>,
    generated_keys: Keys,
    backed_up: bool,
    copied_nsec: bool,
    error: Option<String>,
    identity_store: IdentityStore,
    workspace_store_path: PathBuf,
    workspace_config: WorkspaceConfig,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OnboardingCompleted> for OnboardingView {}

impl OnboardingView {
    pub fn new(
        default_relay: String,
        identity_store: IdentityStore,
        workspace_store_path: PathBuf,
        workspace_config: WorkspaceConfig,
        cx: &mut Context<Self>,
    ) -> Self {
        let relay_input = cx.new(|cx| {
            TextInput::new("https://your-buzz-relay.example", cx).with_value(default_relay)
        });
        let import_input =
            cx.new(|cx| TextInput::new("nsec1... or 64-char hex secret key", cx).masked(true));
        let generated_keys = Keys::generate();

        let sub_import = cx.subscribe(&import_input, |this, _, event, cx| {
            if matches!(event, TextInputEvent::Submit(_)) {
                this.submit(cx);
            }
        });

        Self {
            mode: OnboardingMode::Generate,
            relay_input,
            import_input,
            generated_keys,
            backed_up: false,
            copied_nsec: false,
            error: None,
            identity_store,
            workspace_store_path,
            workspace_config,
            _subscriptions: vec![sub_import],
        }
    }

    fn regenerate_keys(&mut self, cx: &mut Context<Self>) {
        self.generated_keys = Keys::generate();
        self.backed_up = false;
        self.copied_nsec = false;
        self.error = None;
        cx.notify();
    }

    fn copy_generated_nsec(&mut self, cx: &mut Context<Self>) {
        let Ok(nsec) = self.generated_keys.secret_key().to_bech32();
        cx.write_to_clipboard(ClipboardItem::new_string(nsec));
        self.copied_nsec = true;
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let relay_url = self.relay_input.read(cx).text().trim().to_string();
        if relay_url.is_empty()
            || (!relay_url.starts_with("http://") && !relay_url.starts_with("https://"))
        {
            self.error = Some("Enter a valid http:// or https:// Buzz relay URL.".to_string());
            cx.notify();
            return;
        }

        let private_key = match self.mode {
            OnboardingMode::Generate => {
                if !self.backed_up {
                    self.error = Some(
                        "Confirm that you have backed up your generated nsec before continuing."
                            .to_string(),
                    );
                    cx.notify();
                    return;
                }
                self.generated_keys.secret_key().to_secret_hex()
            }
            OnboardingMode::Import => {
                let raw = self.import_input.read(cx).text().trim().to_string();
                match crate::app::BuzzDesktop::validate_private_key(&raw) {
                    Ok(secret_hex) => secret_hex,
                    Err(error) => {
                        self.error = Some(format!("Invalid Nostr secret key: {error}"));
                        cx.notify();
                        return;
                    }
                }
            }
        };

        let storage = match self.identity_store.store(&private_key) {
            Ok(storage) => storage,
            Err(error) => {
                self.error = Some(format!("Could not save identity: {error}"));
                cx.notify();
                return;
            }
        };
        let warning = match storage {
            IdentityStorage::Keyring => None,
            IdentityStorage::File => Some(format!(
                "Keyring unavailable; identity saved to {}",
                self.identity_store.path().display()
            )),
        };

        let active_idx = self.workspace_config.active_index();
        if let Some(active) = self.workspace_config.workspaces.get_mut(active_idx) {
            active.relay = relay_url.clone();
        } else {
            self.workspace_config.workspaces.push(TuiWorkspace {
                id: "default".to_string(),
                name: "default".to_string(),
                relay: relay_url.clone(),
                repos_dir: None,
                auth_tag: None,
            });
            self.workspace_config.active_id = "default".to_string();
        }
        let _ = self.workspace_config.save(&self.workspace_store_path);

        self.error = None;
        cx.emit(OnboardingCompleted {
            private_key,
            relay_url,
            warning,
        });
    }
}

impl Render for OnboardingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let npub = self
            .generated_keys
            .public_key()
            .to_bech32()
            .unwrap_or_else(|_| self.generated_keys.public_key().to_hex());
        let nsec = self
            .generated_keys
            .secret_key()
            .to_bech32()
            .unwrap_or_else(|_| self.generated_keys.secret_key().to_secret_hex());

        let is_generate = self.mode == OnboardingMode::Generate;

        div()
            .size_full()
            .bg(theme::color(palette.bg_rail))
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .child(
                div()
                    .w(px(540.0))
                    .bg(theme::color(palette.bg_sidebar))
                    .border_1()
                    .border_color(theme::color(palette.border))
                    .rounded_xl()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(36.0))
                                    .rounded_lg()
                                    .bg(theme::color(palette.accent))
                                    .text_color(theme::color(palette.accent_text))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child("B"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child("Welcome to Buzz Desktop"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_muted))
                                            .child("Connect to a Buzz relay with your Nostr identity (shared with buzz-tui)"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::color(palette.text_secondary))
                                    .child("Relay URL"),
                            )
                            .child(self.relay_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("mode-generate")
                                    .flex_1()
                                    .py_2()
                                    .px_3()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_center()
                                    .bg(if is_generate {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .text_color(if is_generate {
                                        theme::color(palette.accent_text)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.mode = OnboardingMode::Generate;
                                            this.error = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("Generate New Identity"),
                            )
                            .child(
                                div()
                                    .id("mode-import")
                                    .flex_1()
                                    .py_2()
                                    .px_3()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_sm()
                                    .text_center()
                                    .bg(if !is_generate {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .text_color(if !is_generate {
                                        theme::color(palette.accent_text)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.mode = OnboardingMode::Import;
                                            this.error = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("Import Existing Key"),
                            ),
                    )
                    .child(if is_generate {
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_3()
                            .rounded_lg()
                            .bg(theme::color(palette.bg_input))
                            .border_1()
                            .border_color(theme::color(palette.border))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_muted))
                                            .child("Public key (npub)"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_primary))
                                            .child(npub),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.warning))
                                            .child("Secret key (nsec) — save this securely"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_secondary))
                                            .child(nsec),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("copy-nsec")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                            .text_xs()
                                            .text_color(theme::color(palette.text_primary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.copy_generated_nsec(cx);
                                                }),
                                            )
                                            .child(if self.copied_nsec {
                                                "Copied nsec"
                                            } else {
                                                "Copy nsec"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("regen-key")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                            .text_xs()
                                            .text_color(theme::color(palette.text_secondary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.regenerate_keys(cx);
                                                }),
                                            )
                                            .child("Regenerate"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("backup-confirm")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.backed_up = !this.backed_up;
                                            this.error = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .size(px(16.0))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(if self.backed_up {
                                                theme::color(palette.accent)
                                            } else {
                                                theme::color(palette.border_strong)
                                            })
                                            .bg(if self.backed_up {
                                                theme::color(palette.accent)
                                            } else {
                                                theme::color(palette.bg_sidebar)
                                            })
                                            .text_xs()
                                            .text_color(theme::color(palette.accent_text))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if self.backed_up { "✓" } else { "" }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_secondary))
                                            .child("I have saved a backup of this secret key"),
                                    ),
                            )
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme::color(palette.text_secondary))
                                    .child("Nostr Secret Key (nsec or hex)"),
                            )
                            .child(self.import_input.clone())
                    })
                    .when_some(self.error.clone(), |el, error| {
                        el.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .bg(theme::color(palette.danger).opacity(0.15))
                                .border_1()
                                .border_color(theme::color(palette.danger))
                                .text_xs()
                                .text_color(theme::color(palette.danger))
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .id("onboarding-continue")
                            .w_full()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.accent))
                            .hover(|s| s.bg(theme::color(palette.accent_hover)))
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme::color(palette.accent_text))
                            .text_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.submit(cx);
                                }),
                            )
                            .child("Connect to Buzz"),
                    ),
            )
    }
}
