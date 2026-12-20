use buzz_app_core::client::{ConversationKind, Message};
use buzz_app_core::refresh::RefreshKind;
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, FontWeight, MouseButton, SharedString, Window,
};

use crate::app::{ActiveModal, BuzzDesktop, RightPanel};
use crate::state::{
    channel_display_name, format_date_header, format_pubkey_label, format_timestamp,
    is_diff_message, is_system_row, parse_message_blocks, render_message_text,
    should_group_with_previous, DiffLineKind, MessageBlock,
};
use crate::theme;

impl BuzzDesktop {
    pub fn render_timeline(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = theme::current(cx);
        let own_pk = self.own_pubkey_hex();
        let header_channel = self.active_channel().cloned();
        let is_forum = header_channel
            .as_ref()
            .is_some_and(|c| c.channel_type.eq_ignore_ascii_case("forum"));
        let channel_title = header_channel
            .as_ref()
            .map(|c| {
                let prefix = if c.kind == ConversationKind::DirectMessage {
                    "@"
                } else if c.channel_type.eq_ignore_ascii_case("forum") {
                    "▤"
                } else {
                    "#"
                };
                format!(
                    "{prefix} {}",
                    channel_display_name(c, own_pk.as_deref(), &self.profiles)
                )
            })
            .unwrap_or_else(|| "Select a channel".to_string());
        let channel_topic = header_channel
            .as_ref()
            .map(|c| {
                if !c.topic.trim().is_empty() {
                    c.topic.clone()
                } else if !c.purpose.trim().is_empty() {
                    c.purpose.clone()
                } else {
                    c.description.clone()
                }
            })
            .unwrap_or_default();
        let member_count = self.active_channel_members.len();
        let active_id = self.active_channel_id.clone();
        let is_muted = active_id
            .as_deref()
            .is_some_and(|id| self.muted_channel_ids.contains(id));
        let typing_label = self.active_typing_label();
        let mention_candidates = self.mention_candidates(cx);
        let pending_attachments = self.pending_attachments.clone();
        let is_editing = self.editing_message_id.is_some();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .h(px(56.0))
                    .px_4()
                    .border_b_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child(channel_title),
                                    )
                                    .when(is_forum, |el| {
                                        el.child(
                                            div()
                                                .px_2()
                                                .py(px(1.0))
                                                .rounded_full()
                                                .bg(theme::color(palette.accent_soft))
                                                .text_xs()
                                                .text_color(theme::color(palette.accent))
                                                .child("Forum"),
                                        )
                                    })
                                    .when(member_count > 0, |el| {
                                        el.child(
                                            div()
                                                .px_2()
                                                .py(px(1.0))
                                                .rounded_full()
                                                .bg(theme::color(palette.bg_surface))
                                                .text_xs()
                                                .text_color(theme::color(palette.text_muted))
                                                .child(format!("{member_count} members")),
                                        )
                                    }),
                            )
                            .when(!channel_topic.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child(channel_topic),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(active_id.clone(), |el, id| {
                                el.child(
                                    div()
                                        .id("hdr-mute")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(theme::color(palette.bg_surface))
                                        .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                        .text_xs()
                                        .text_color(if is_muted {
                                            theme::color(palette.warning)
                                        } else {
                                            theme::color(palette.text_secondary)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_channel_mute(id.clone(), cx);
                                            }),
                                        )
                                        .child(if is_muted { "Muted" } else { "Mute" }),
                                )
                            })
                            .when_some(active_id.clone(), |el, _| {
                                el.child(
                                    div()
                                        .id("hdr-canvas")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(if self.right_panel == RightPanel::Canvas {
                                            theme::color(palette.accent_soft)
                                        } else {
                                            theme::color(palette.bg_surface)
                                        })
                                        .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                        .text_xs()
                                        .text_color(if self.right_panel == RightPanel::Canvas {
                                            theme::color(palette.accent)
                                        } else {
                                            theme::color(palette.text_secondary)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.open_canvas_panel(cx);
                                            }),
                                        )
                                        .child("Canvas"),
                                )
                            })
                            .child(
                                div()
                                    .id("hdr-search")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(if self.right_panel == RightPanel::Search {
                                        theme::color(palette.accent_soft)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                    .text_xs()
                                    .text_color(if self.right_panel == RightPanel::Search {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_search_panel(window, cx);
                                        }),
                                    )
                                    .child("Search"),
                            )
                            .child(
                                div()
                                    .id("hdr-agents")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(if self.right_panel == RightPanel::Agents {
                                        theme::color(palette.accent_soft)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                    .text_xs()
                                    .text_color(if self.right_panel == RightPanel::Agents {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.open_agents_panel(cx);
                                        }),
                                    )
                                    .child("Agents"),
                            )
                            .child(
                                div()
                                    .id("hdr-refresh")
                                    .px_2()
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
                                            this.request_refresh(RefreshKind::Full);
                                            cx.notify();
                                        }),
                                    )
                                    .child("↻"),
                            ),
                    ),
            )
            .when_some(self.banner_error.clone(), |el, error| {
                el.child(
                    div()
                        .px_4()
                        .py_2()
                        .bg(theme::color(palette.danger).opacity(0.15))
                        .border_b_1()
                        .border_color(theme::color(palette.danger))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .text_color(theme::color(palette.danger))
                        .child(error)
                        .child(
                            div()
                                .id("dismiss-error")
                                .cursor_pointer()
                                .px_2()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.banner_error = None;
                                        cx.notify();
                                    }),
                                )
                                .child("✕"),
                        ),
                )
            })
            .when_some(self.banner_notice.clone(), |el, notice| {
                el.child(
                    div()
                        .px_4()
                        .py_2()
                        .bg(theme::color(palette.accent_soft))
                        .border_b_1()
                        .border_color(theme::color(palette.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .text_color(theme::color(palette.accent))
                        .child(notice)
                        .child(
                            div()
                                .id("dismiss-notice")
                                .cursor_pointer()
                                .px_2()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.banner_notice = None;
                                        cx.notify();
                                    }),
                                )
                                .child("✕"),
                        ),
                )
            })
            .child(self.render_message_feed(is_forum, cx))
            .child(
                div()
                    .px_4()
                    .pb_3()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(is_editing, |el| {
                        el.child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(theme::color(palette.accent_soft))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::color(palette.accent))
                                        .child("Editing message — press Enter to save or Esc to cancel"),
                                )
                                .child(
                                    div()
                                        .id("cancel-edit-btn")
                                        .cursor_pointer()
                                        .text_color(theme::color(palette.text_secondary))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.cancel_edit(cx);
                                            }),
                                        )
                                        .child("Cancel"),
                                ),
                        )
                    })
                    .when(!mention_candidates.is_empty(), |el| {
                        el.child(
                            div()
                                .p_2()
                                .rounded_md()
                                .bg(theme::color(palette.bg_sidebar))
                                .border_1()
                                .border_color(theme::color(palette.border_strong))
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .children(mention_candidates.into_iter().enumerate().map(
                                    |(idx, (label, pk))| {
                                        let display = label.clone();
                                        div()
                                            .id(SharedString::from(format!("mention-{idx}")))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .hover(|s| {
                                                s.bg(theme::color(palette.accent_soft))
                                                    .text_color(theme::color(palette.accent))
                                            })
                                            .text_xs()
                                            .text_color(theme::color(palette.text_primary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.apply_mention(
                                                        label.clone(),
                                                        pk.clone(),
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(format!("@{display}"))
                                    },
                                )),
                        )
                    })
                    .when(!pending_attachments.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap_1().children(
                            pending_attachments.into_iter().enumerate().map(|(idx, path)| {
                                let name = std::path::Path::new(&path)
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&path)
                                    .to_string();
                                div()
                                    .id(SharedString::from(format!("att-chip-{idx}")))
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(theme::color(palette.bg_surface))
                                    .border_1()
                                    .border_color(theme::color(palette.border))
                                    .text_xs()
                                    .text_color(theme::color(palette.text_secondary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if idx < this.pending_attachments.len() {
                                                this.pending_attachments.remove(idx);
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .child(format!("📎 {name} ✕"))
                            }),
                        ))
                    })
                    .when_some(typing_label, |el, label| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.accent))
                                .child(label),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("attach-file-btn")
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(theme::color(palette.bg_surface))
                                    .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                    .text_sm()
                                    .text_color(theme::color(palette.text_secondary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.open_modal(ActiveModal::AttachFile, window, cx);
                                        }),
                                    )
                                    .child("📎"),
                            )
                            .child(div().flex_1().child(self.composer.clone()))
                            .child(
                                div()
                                    .id("send-message-btn")
                                    .px_4()
                                    .py_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(theme::color(palette.accent))
                                    .hover(|s| s.bg(theme::color(palette.accent_hover)))
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.accent_text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            let text = this.composer.read(cx).text().to_string();
                                            this.send_channel_message(text, cx);
                                        }),
                                    )
                                    .child(if is_editing { "Save" } else { "Send" }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_muted))
                            .child("Enter to send · Shift+Enter newline · @ to mention · ⌘/Ctrl+K switcher"),
                    ),
            )
    }

    fn render_message_feed(&self, is_forum: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let own_pk = self.own_pubkey_hex();
        let messages = self.messages.clone();
        let mut rows = Vec::with_capacity(messages.len());
        let mut prev_date = String::new();

        for (index, msg) in messages.iter().enumerate() {
            let previous = index.checked_sub(1).and_then(|i| messages.get(i));
            let date_header = format_date_header(msg.created_at);
            let show_date = !date_header.is_empty() && date_header != prev_date;
            if show_date {
                prev_date = date_header.clone();
            }
            let grouped = !show_date && !is_forum && should_group_with_previous(previous, msg);
            rows.push(self.render_message_row(
                msg,
                show_date.then_some(date_header),
                grouped,
                own_pk.as_deref(),
                false,
                is_forum,
                cx,
            ));
        }

        div()
            .id("timeline-scroll")
            .flex_1()
            .overflow_y_scroll()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_1()
            .when(self.window_has_more, |el| {
                el.child(
                    div().w_full().pb_2().flex().justify_center().child(
                        div()
                            .id("load-older-btn")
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
                                    this.load_older_messages(cx);
                                }),
                            )
                            .child(if self.loading_older {
                                "Loading older messages…"
                            } else {
                                "Load older messages"
                            }),
                    ),
                )
            })
            .when(self.messages.is_empty(), |el| {
                el.child(
                    div()
                        .flex_1()
                        .py_12()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::color(palette.text_secondary))
                                .child(if self.active_channel_id.is_some() {
                                    "No messages in this channel yet"
                                } else {
                                    "Choose a channel from the sidebar"
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child(
                                    "Messages sync live from your Buzz relay and local LMDB cache.",
                                ),
                        ),
                )
            })
            .children(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_message_row(
        &self,
        message: &Message,
        date_divider: Option<String>,
        grouped: bool,
        own_pk: Option<&str>,
        in_thread: bool,
        is_forum: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = theme::current(cx);
        let rendered_body = render_message_text(message, &self.profiles);
        let is_system = is_system_row(message);
        let author_name = format_pubkey_label(&message.pubkey, &self.profiles);
        let timestamp = format_timestamp(message.created_at);
        let edited = message.edited_at.is_some();
        let is_own = own_pk == Some(message.pubkey.as_str());
        let summary = (!in_thread)
            .then(|| self.thread_summaries.get(&message.id).cloned())
            .flatten()
            .filter(|s| s.reply_count > 0);
        let reactions = self
            .reactions_by_event
            .get(&message.id)
            .cloned()
            .unwrap_or_default();
        let blocks = parse_message_blocks(&rendered_body, is_diff_message(message));

        let msg_id = message.id.clone();
        let copy_content = rendered_body.clone();
        let edit_content = message.content.clone();

        div()
            .flex()
            .flex_col()
            .when_some(date_divider, |el, date| {
                el.child(
                    div()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().h(px(1.0)).bg(theme::color(palette.border)))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::color(palette.text_muted))
                                .child(date),
                        )
                        .child(div().flex_1().h(px(1.0)).bg(theme::color(palette.border))),
                )
            })
            .child(if is_system {
                div()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .text_color(theme::color(palette.text_muted))
                    .child(format!("{timestamp}  {rendered_body}"))
            } else {
                let reply_id = msg_id.clone();
                let react_thumbs_id = msg_id.clone();
                let react_party_id = msg_id.clone();
                let react_heart_id = msg_id.clone();
                let edit_id = msg_id.clone();
                let delete_id = msg_id.clone();
                let thread_btn_id = msg_id.clone();
                let vote_up_id = msg_id.clone();
                let vote_down_id = msg_id.clone();
                let own_pk_owned = own_pk.map(str::to_string);

                div()
                    .px_2()
                    .py(if grouped { px(2.0) } else { px(6.0) })
                    .rounded_md()
                    .when(is_forum && !in_thread, |el| {
                        el.mb_2()
                            .p_3()
                            .bg(theme::color(palette.bg_sidebar))
                            .border_1()
                            .border_color(theme::color(palette.border))
                    })
                    .hover(|s| s.bg(theme::color(palette.bg_surface).opacity(0.45)))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_3()
                    .child(if grouped {
                        div()
                            .w(px(34.0))
                            .pt(px(2.0))
                            .text_xs()
                            .text_color(theme::color(palette.text_muted))
                            .child(timestamp.clone())
                    } else {
                        div()
                            .size(px(34.0))
                            .rounded_md()
                            .bg(theme::avatar_color(&message.pubkey))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.accent_text))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(theme::initials(&author_name))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .overflow_hidden()
                            .when(!grouped, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(theme::color(
                                                            palette.text_primary,
                                                        ))
                                                        .child(author_name),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme::color(
                                                            palette.text_muted,
                                                        ))
                                                        .child(timestamp),
                                                )
                                                .when(edited, |el| {
                                                    el.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .child("(edited)"),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .when(is_forum, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "vote-up-{vote_up_id}"
                                                            )))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.success,
                                                            ))
                                                            .hover(|s| {
                                                                s.bg(theme::color(
                                                                    palette.bg_surface_hover,
                                                                ))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.vote_message(
                                                                            vote_up_id.clone(),
                                                                            "up",
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child("▲"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "vote-down-{vote_down_id}"
                                                            )))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.danger,
                                                            ))
                                                            .hover(|s| {
                                                                s.bg(theme::color(
                                                                    palette.bg_surface_hover,
                                                                ))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.vote_message(
                                                                            vote_down_id.clone(),
                                                                            "down",
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child("▼"),
                                                    )
                                                })
                                                .when(!in_thread, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "act-reply-{reply_id}"
                                                            )))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .hover(|s| {
                                                                s.bg(theme::color(
                                                                    palette.bg_surface_hover,
                                                                ))
                                                                .text_color(theme::color(
                                                                    palette.text_primary,
                                                                ))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.open_thread(
                                                                            reply_id.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child("Reply"),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "act-up-{react_thumbs_id}"
                                                        )))
                                                        .px_1()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .hover(|s| {
                                                            s.bg(theme::color(
                                                                palette.bg_surface_hover,
                                                            ))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.toggle_reaction(
                                                                    react_thumbs_id.clone(),
                                                                    "👍".to_string(),
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("👍"),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "act-party-{react_party_id}"
                                                        )))
                                                        .px_1()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .hover(|s| {
                                                            s.bg(theme::color(
                                                                palette.bg_surface_hover,
                                                            ))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.toggle_reaction(
                                                                    react_party_id.clone(),
                                                                    "🎉".to_string(),
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("🎉"),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "act-heart-{react_heart_id}"
                                                        )))
                                                        .px_1()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .hover(|s| {
                                                            s.bg(theme::color(
                                                                palette.bg_surface_hover,
                                                            ))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.toggle_reaction(
                                                                    react_heart_id.clone(),
                                                                    "❤️".to_string(),
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("❤️"),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "act-copy-{msg_id}"
                                                        )))
                                                        .px_1()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .text_color(theme::color(
                                                            palette.text_muted,
                                                        ))
                                                        .hover(|s| {
                                                            s.bg(theme::color(
                                                                palette.bg_surface_hover,
                                                            ))
                                                            .text_color(theme::color(
                                                                palette.text_primary,
                                                            ))
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(
                                                                        copy_content.clone(),
                                                                    ),
                                                                );
                                                                this.banner_notice = Some(
                                                                    "Copied message".to_string(),
                                                                );
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child("Copy"),
                                                )
                                                .when(is_own && !in_thread, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "act-edit-{edit_id}"
                                                            )))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .hover(|s| {
                                                                s.bg(theme::color(
                                                                    palette.bg_surface_hover,
                                                                ))
                                                                .text_color(theme::color(
                                                                    palette.accent,
                                                                ))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.begin_edit_message(
                                                                            edit_id.clone(),
                                                                            edit_content.clone(),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child("Edit"),
                                                    )
                                                })
                                                .when(is_own, |el| {
                                                    el.child(
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "act-del-{delete_id}"
                                                            )))
                                                            .px_1()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .hover(|s| {
                                                                s.bg(theme::color(palette.danger)
                                                                    .opacity(0.2))
                                                                    .text_color(theme::color(
                                                                        palette.danger,
                                                                    ))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.delete_message(
                                                                            delete_id.clone(),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child("Del"),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            .children(blocks.into_iter().map(|block| {
                                match block {
                                    MessageBlock::Paragraph(text) => div()
                                        .text_sm()
                                        .text_color(theme::color(palette.text_primary))
                                        .child(text),
                                    MessageBlock::Quote(text) => div()
                                        .pl_3()
                                        .py_1()
                                        .border_l_2()
                                        .border_color(theme::color(palette.accent))
                                        .text_sm()
                                        .text_color(theme::color(palette.text_secondary))
                                        .child(text),
                                    MessageBlock::CodeBlock { language, code } => div()
                                        .my_1()
                                        .p_2()
                                        .rounded_md()
                                        .bg(theme::color(palette.bg_code))
                                        .border_1()
                                        .border_color(theme::color(palette.border))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .when_some(language, |el, lang| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::color(palette.text_muted))
                                                    .child(lang),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme::color(palette.text_primary))
                                                .child(code),
                                        ),
                                    MessageBlock::DiffBlock(lines) => div()
                                        .my_1()
                                        .p_2()
                                        .rounded_md()
                                        .bg(theme::color(palette.bg_code))
                                        .border_1()
                                        .border_color(theme::color(palette.border))
                                        .flex()
                                        .flex_col()
                                        .children(lines.into_iter().map(|line| {
                                            let (bg, fg) = match line.kind {
                                                DiffLineKind::Added => {
                                                    (Some(palette.diff_add_bg), palette.diff_add_fg)
                                                }
                                                DiffLineKind::Removed => {
                                                    (Some(palette.diff_del_bg), palette.diff_del_fg)
                                                }
                                                DiffLineKind::Hunk => (None, palette.info),
                                                DiffLineKind::Context => {
                                                    (None, palette.text_secondary)
                                                }
                                            };
                                            div()
                                                .px_1()
                                                .when_some(bg, |el, hex| el.bg(theme::color(hex)))
                                                .text_xs()
                                                .text_color(theme::color(fg))
                                                .child(line.text)
                                        })),
                                }
                            }))
                            .when(!reactions.is_empty(), |el| {
                                let event_id_for_rx = msg_id.clone();
                                el.child(div().pt_1().flex().flex_wrap().gap_1().children(
                                    reactions.into_iter().enumerate().map(|(idx, reaction)| {
                                        let reacted = own_pk_owned
                                            .as_ref()
                                            .is_some_and(|pk| reaction.pubkeys.contains(pk));
                                        let rx_event_id = event_id_for_rx.clone();
                                        let rx_emoji = reaction.emoji.clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "rx-{rx_event_id}-{idx}"
                                            )))
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .border_1()
                                            .border_color(if reacted {
                                                theme::color(palette.accent)
                                            } else {
                                                theme::color(palette.border)
                                            })
                                            .bg(if reacted {
                                                theme::color(palette.accent_soft)
                                            } else {
                                                theme::color(palette.bg_surface)
                                            })
                                            .text_xs()
                                            .text_color(theme::color(palette.text_primary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_reaction(
                                                        rx_event_id.clone(),
                                                        rx_emoji.clone(),
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(format!("{} {}", reaction.emoji, reaction.count))
                                    }),
                                ))
                            })
                            .when_some(summary, |el, summary| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "thread-pill-{thread_btn_id}"
                                        )))
                                        .mt_1()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(theme::color(palette.bg_surface))
                                        .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::color(palette.info))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.open_thread(thread_btn_id.clone(), cx);
                                            }),
                                        )
                                        .child(format!(
                                            "{} {} →",
                                            summary.reply_count,
                                            if summary.reply_count == 1 {
                                                "reply"
                                            } else {
                                                "replies"
                                            }
                                        )),
                                )
                            }),
                    )
            })
    }
}
