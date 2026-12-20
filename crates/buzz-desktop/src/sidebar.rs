use buzz_app_core::client::{Channel, ConversationKind, PresenceStatus};
use buzz_app_core::local_relay::SyncStatus;
use buzz_app_core::refresh::{ChannelScope, RefreshKind};
use gpui::{div, prelude::*, px, Context, FontWeight, MouseButton, SharedString};

use crate::app::{ActiveModal, BuzzDesktop};
use crate::state::{channel_display_name, group_channels, relay_host_label};
use crate::theme;

impl BuzzDesktop {
    pub fn render_workspace_rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_ws_id = self.active_workspace_id().to_string();
        let sync_color = match self.sync_status {
            Some(SyncStatus::Online) => theme::color(theme::SUCCESS),
            Some(SyncStatus::Syncing | SyncStatus::Cached) => theme::color(theme::INFO),
            Some(SyncStatus::Degraded) => theme::color(theme::WARNING),
            Some(SyncStatus::Offline) => theme::color(theme::DANGER),
            None => theme::color(theme::TEXT_MUTED),
        };
        let presence_color = match self.presence {
            PresenceStatus::Online => theme::color(theme::SUCCESS),
            PresenceStatus::Away => theme::color(theme::WARNING),
            PresenceStatus::Offline => theme::color(theme::TEXT_MUTED),
        };
        let workspaces = self.workspace_config.workspaces.clone();

        div()
            .w(px(60.0))
            .h_full()
            .bg(theme::color(theme::BG_RAIL))
            .border_r_1()
            .border_color(theme::color(theme::BORDER))
            .py_3()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .children(workspaces.into_iter().map(|ws| {
                        let is_active = ws.id == active_ws_id;
                        let ws_id = ws.id.clone();
                        let label = theme::initials(&ws.name);
                        div()
                            .id(SharedString::from(format!("ws-{}", ws.id)))
                            .size(px(38.0))
                            .rounded_lg()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .bg(if is_active {
                                theme::color(theme::ACCENT)
                            } else {
                                theme::color(theme::BG_SURFACE)
                            })
                            .text_color(if is_active {
                                theme::color(theme::ACCENT_TEXT)
                            } else {
                                theme::color(theme::TEXT_PRIMARY)
                            })
                            .border_1()
                            .border_color(if is_active {
                                theme::color(theme::ACCENT_HOVER)
                            } else {
                                theme::color(theme::BORDER)
                            })
                            .hover(|s| {
                                if is_active {
                                    s.bg(theme::color(theme::ACCENT_HOVER))
                                } else {
                                    s.bg(theme::color(theme::BG_SURFACE_HOVER))
                                }
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.switch_workspace(ws_id.clone(), cx);
                                }),
                            )
                            .child(label)
                    }))
                    .child(
                        div()
                            .id("add-workspace-btn")
                            .size(px(38.0))
                            .rounded_lg()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_lg()
                            .bg(theme::color(theme::BG_SIDEBAR))
                            .border_1()
                            .border_color(theme::color(theme::BORDER))
                            .text_color(theme::color(theme::TEXT_SECONDARY))
                            .hover(|s| {
                                s.bg(theme::color(theme::BG_SURFACE_HOVER))
                                    .text_color(theme::color(theme::TEXT_PRIMARY))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.open_modal(ActiveModal::AddWorkspace, window, cx);
                                }),
                            )
                            .child("+"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(div().size(px(10.0)).rounded_full().bg(sync_color))
                    .child(
                        div()
                            .id("presence-toggle")
                            .size(px(34.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(theme::color(theme::BG_SURFACE))
                            .border_2()
                            .border_color(presence_color)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(theme::TEXT_PRIMARY))
                            .hover(|s| s.bg(theme::color(theme::BG_SURFACE_HOVER)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.cycle_presence(cx);
                                }),
                            )
                            .child(theme::initials(&self.own_npub_short())),
                    ),
            )
    }

    pub fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let ws_name = self
            .active_workspace()
            .map(|ws| ws.name.clone())
            .unwrap_or_else(|| "Buzz".to_string());
        let relay_host = relay_host_label(self.cli.relay_url());
        let sync_text = self
            .sync_status
            .map(|s| format!("local {}", s.as_str()))
            .unwrap_or_else(|| "direct".to_string());
        let filter_text = self.sidebar_filter.read(cx).text().to_string();
        let own_pk = self.own_pubkey_hex();
        let grouped = group_channels(
            &self.channels,
            &self.starred_channel_ids,
            &filter_text,
            own_pk.as_deref(),
            &self.profiles,
        );
        let is_conversations = self.channel_scope == ChannelScope::Conversations;

        div()
            .w(px(268.0))
            .h_full()
            .bg(theme::color(theme::BG_SIDEBAR))
            .border_r_1()
            .border_color(theme::color(theme::BORDER))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .px_3()
                    .py_3()
                    .border_b_1()
                    .border_color(theme::color(theme::BORDER))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(theme::TEXT_PRIMARY))
                                            .child(ws_name),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(theme::TEXT_MUTED))
                                            .child(format!("{relay_host} · {sync_text}")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("quick-jump-btn")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(theme::color(theme::BG_SURFACE))
                                    .hover(|s| s.bg(theme::color(theme::BG_SURFACE_HOVER)))
                                    .text_xs()
                                    .text_color(theme::color(theme::TEXT_SECONDARY))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_modal(ActiveModal::QuickSwitcher, window, cx);
                                        }),
                                    )
                                    .child("⌘K"),
                            ),
                    )
                    .child(self.sidebar_filter.clone())
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                div()
                                    .id("scope-conversations")
                                    .flex_1()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_center()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(if is_conversations {
                                        theme::color(theme::BG_SURFACE_ACTIVE)
                                    } else {
                                        theme::color(theme::BG_INPUT)
                                    })
                                    .text_color(if is_conversations {
                                        theme::color(theme::TEXT_PRIMARY)
                                    } else {
                                        theme::color(theme::TEXT_MUTED)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if this.channel_scope != ChannelScope::Conversations {
                                                this.channel_scope = ChannelScope::Conversations;
                                                this.request_refresh(RefreshKind::Full);
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child("Joined"),
                            )
                            .child(
                                div()
                                    .id("scope-open")
                                    .flex_1()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_center()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(if !is_conversations {
                                        theme::color(theme::BG_SURFACE_ACTIVE)
                                    } else {
                                        theme::color(theme::BG_INPUT)
                                    })
                                    .text_color(if !is_conversations {
                                        theme::color(theme::TEXT_PRIMARY)
                                    } else {
                                        theme::color(theme::TEXT_MUTED)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if this.channel_scope != ChannelScope::OpenChannels {
                                                this.channel_scope = ChannelScope::OpenChannels;
                                                this.request_refresh(RefreshKind::Full);
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child("Browse"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("sidebar-channel-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(!grouped.starred.is_empty(), |el| {
                        el.child(self.render_channel_section(
                            "STARRED",
                            &grouped.starred,
                            None,
                            !is_conversations,
                            cx,
                        ))
                    })
                    .child(self.render_channel_section(
                        if is_conversations {
                            "CHANNELS"
                        } else {
                            "OPEN CHANNELS"
                        },
                        &grouped.channels,
                        is_conversations.then_some(ActiveModal::CreateChannel),
                        !is_conversations,
                        cx,
                    ))
                    .when(is_conversations, |el| {
                        el.child(self.render_channel_section(
                            "DIRECT MESSAGES",
                            &grouped.direct_messages,
                            Some(ActiveModal::NewDm),
                            false,
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(theme::color(theme::BORDER))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(theme::color(theme::TEXT_MUTED))
                    .child(self.own_npub_short())
                    .child(self.presence.as_str()),
            )
    }

    fn render_channel_section(
        &self,
        title: &'static str,
        items: &[Channel],
        add_modal: Option<ActiveModal>,
        show_join: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_id = self.active_channel_id.clone();
        let own_pk = self.own_pubkey_hex();

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::color(theme::TEXT_MUTED))
                            .child(title),
                    )
                    .when_some(add_modal, |el, modal| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("add-{title}")))
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(theme::color(theme::TEXT_SECONDARY))
                                .hover(|s| {
                                    s.bg(theme::color(theme::BG_SURFACE_HOVER))
                                        .text_color(theme::color(theme::TEXT_PRIMARY))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        this.open_modal(modal, window, cx);
                                    }),
                                )
                                .child("+"),
                        )
                    }),
            )
            .when(items.is_empty(), |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(theme::color(theme::TEXT_MUTED))
                        .child("None"),
                )
            })
            .children(items.iter().map(|channel| {
                let id = channel.id.clone();
                let is_active = active_id.as_deref() == Some(id.as_str());
                let unread = self.unread_counts.get(&id).copied().unwrap_or(0);
                let muted = self.muted_channel_ids.contains(&id);
                let starred = self.starred_channel_ids.contains(&id);
                let prefix = if channel.kind == ConversationKind::DirectMessage {
                    "@"
                } else if channel.visibility.eq_ignore_ascii_case("private") {
                    "🔒"
                } else {
                    "#"
                };
                let label = channel_display_name(channel, own_pk.as_deref(), &self.profiles);
                let select_id = id.clone();
                let join_id = id.clone();
                let star_id = id.clone();

                div()
                    .id(SharedString::from(format!("chan-{id}")))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .bg(if is_active {
                        theme::color(theme::BG_SURFACE_ACTIVE)
                    } else {
                        theme::color(theme::BG_SIDEBAR)
                    })
                    .hover(|s| {
                        if is_active {
                            s.bg(theme::color(theme::BG_SURFACE_ACTIVE))
                        } else {
                            s.bg(theme::color(theme::BG_SURFACE))
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.select_channel(select_id.clone(), cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if is_active {
                                        theme::color(theme::ACCENT)
                                    } else {
                                        theme::color(theme::TEXT_MUTED)
                                    })
                                    .child(prefix),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(if unread > 0 || is_active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if muted {
                                        theme::color(theme::TEXT_MUTED)
                                    } else if is_active || unread > 0 {
                                        theme::color(theme::TEXT_PRIMARY)
                                    } else {
                                        theme::color(theme::TEXT_SECONDARY)
                                    })
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(show_join, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("join-{join_id}")))
                                        .px_2()
                                        .py(px(1.0))
                                        .rounded_sm()
                                        .bg(theme::color(theme::ACCENT))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::color(theme::ACCENT_TEXT))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.join_channel(join_id.clone(), cx);
                                            }),
                                        )
                                        .child("Join"),
                                )
                            })
                            .when(!show_join && unread > 0, |el| {
                                el.child(
                                    div()
                                        .px_1()
                                        .rounded_full()
                                        .bg(theme::color(theme::ACCENT))
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme::color(theme::ACCENT_TEXT))
                                        .child(unread.to_string()),
                                )
                            })
                            .when(!show_join && is_active, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("star-{star_id}")))
                                        .px_1()
                                        .text_xs()
                                        .text_color(if starred {
                                            theme::color(theme::ACCENT)
                                        } else {
                                            theme::color(theme::TEXT_MUTED)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_channel_star(star_id.clone(), cx);
                                            }),
                                        )
                                        .child(if starred { "★" } else { "☆" }),
                                )
                            }),
                    )
            }))
    }
}
