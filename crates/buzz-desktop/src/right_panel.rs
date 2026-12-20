use gpui::{div, prelude::*, px, Context, FontWeight, MouseButton, SharedString};

use crate::app::{BuzzDesktop, RightPanel};
use crate::state::{format_pubkey_label, format_timestamp, render_message_text};
use crate::theme;

impl BuzzDesktop {
    pub fn render_right_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let title = match self.right_panel {
            RightPanel::Thread => "Thread",
            RightPanel::Agents => "Relay Agents",
            RightPanel::Search => "Search Messages",
            RightPanel::None => "",
        };

        div()
            .w(px(360.0))
            .h_full()
            .bg(theme::color(palette.bg_panel))
            .border_l_1()
            .border_color(theme::color(palette.border))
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
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.text_primary))
                            .child(title),
                    )
                    .child(
                        div()
                            .id("close-right-panel")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.right_panel = RightPanel::None;
                                    cx.notify();
                                }),
                            )
                            .child("✕"),
                    ),
            )
            .child(match self.right_panel {
                RightPanel::Thread => self.render_thread_panel_body(cx).into_any_element(),
                RightPanel::Agents => self.render_agents_panel_body(cx).into_any_element(),
                RightPanel::Search => self.render_search_panel_body(cx).into_any_element(),
                RightPanel::None => div().into_any_element(),
            })
    }

    fn render_thread_panel_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let own_pk = self.own_pubkey_hex();
        let root_msg = self
            .active_thread_root_id
            .as_deref()
            .and_then(|root_id| self.messages.iter().find(|m| m.id == root_id))
            .cloned();
        let replies: Vec<_> = self
            .thread_messages
            .iter()
            .filter(|m| Some(m.id.as_str()) != self.active_thread_root_id.as_deref())
            .cloned()
            .collect();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .id("thread-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when_some(root_msg, |el, root| {
                        el.child(
                            div()
                                .pb_2()
                                .border_b_1()
                                .border_color(theme::color(palette.border))
                                .child(self.render_message_row(
                                    &root,
                                    None,
                                    false,
                                    own_pk.as_deref(),
                                    true,
                                    false,
                                    cx,
                                )),
                        )
                    })
                    .when(self.thread_loading, |el| {
                        el.child(
                            div()
                                .py_4()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Loading replies…"),
                        )
                    })
                    .when(!self.thread_loading && replies.is_empty(), |el| {
                        el.child(
                            div()
                                .py_4()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("No replies yet. Start the thread below."),
                        )
                    })
                    .children(replies.iter().map(|reply| {
                        self.render_message_row(
                            reply,
                            None,
                            false,
                            own_pk.as_deref(),
                            true,
                            false,
                            cx,
                        )
                    })),
            )
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.thread_composer.clone()))
                    .child(
                        div()
                            .id("send-thread-btn")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.accent))
                            .hover(|s| s.bg(theme::color(palette.accent_hover)))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.accent_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let text = this.thread_composer.read(cx).text().to_string();
                                    this.send_thread_reply(text, cx);
                                }),
                            )
                            .child("Reply"),
                    ),
            )
    }

    fn render_agents_panel_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let agents = self.agents.clone();

        div()
            .id("agents-scroll")
            .flex_1()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.agents_loading, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme::color(palette.text_muted))
                        .child("Loading relay agents…"),
                )
            })
            .when(!self.agents_loading && agents.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme::color(palette.text_muted))
                        .child("No agents advertised on this relay."),
                )
            })
            .children(agents.into_iter().map(|agent| {
                let status_color = match agent.status.to_ascii_lowercase().as_str() {
                    "online" | "active" => theme::color(palette.success),
                    "busy" | "away" => theme::color(palette.warning),
                    _ => theme::color(palette.text_muted),
                };
                let subtitle = [
                    agent.model.clone(),
                    agent.provider.clone(),
                    (!agent.agent_type.is_empty()).then_some(agent.agent_type.clone()),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                let dm_pubkey = agent.pubkey.clone();
                let name = if agent.name.trim().is_empty() {
                    format_pubkey_label(&agent.pubkey, &self.profiles)
                } else {
                    agent.name.clone()
                };

                div()
                    .p_3()
                    .rounded_lg()
                    .bg(theme::color(palette.bg_surface))
                    .border_1()
                    .border_color(theme::color(palette.border))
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
                                    .items_center()
                                    .gap_2()
                                    .child(div().size(px(8.0)).rounded_full().bg(status_color))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child(name),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("dm-agent-{}", agent.pubkey)))
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(theme::color(palette.accent))
                                    .hover(|s| s.bg(theme::color(palette.accent_hover)))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::color(palette.accent_text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.open_dm_with(dm_pubkey.clone(), cx);
                                        }),
                                    )
                                    .child("DM"),
                            ),
                    )
                    .when(!subtitle.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_secondary))
                                .child(subtitle),
                        )
                    })
                    .when(!agent.capabilities.is_empty(), |el| {
                        el.child(div().flex().flex_wrap().gap_1().children(
                            agent.capabilities.iter().take(6).map(|cap| {
                                div()
                                    .px_2()
                                    .py(px(1.0))
                                    .rounded_sm()
                                    .bg(theme::color(palette.bg_input))
                                    .text_xs()
                                    .text_color(theme::color(palette.text_muted))
                                    .child(cap.clone())
                            }),
                        ))
                    })
            }))
    }

    fn render_search_panel_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let results = self.search_results.clone();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .p_3()
                    .border_b_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.search_input.clone()))
                    .child(
                        div()
                            .id("run-search-btn")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.accent))
                            .hover(|s| s.bg(theme::color(palette.accent_hover)))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.accent_text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let query = this.search_input.read(cx).text().to_string();
                                    this.run_search(query, cx);
                                }),
                            )
                            .child("Go"),
                    ),
            )
            .child(
                div()
                    .id("search-results-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(self.search_loading, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Searching…"),
                        )
                    })
                    .when(!self.search_loading && results.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Type a query and press Enter to search relay messages."),
                        )
                    })
                    .children(results.into_iter().map(|msg| {
                        let author = format_pubkey_label(&msg.pubkey, &self.profiles);
                        let ts = format_timestamp(msg.created_at);
                        let body = render_message_text(&msg, &self.profiles);
                        let channel_id = msg.channel_id.clone();
                        let channel_name = self
                            .channels
                            .iter()
                            .find(|c| c.id == channel_id)
                            .map(|c| format!("#{}", c.name))
                            .unwrap_or_else(|| "channel".to_string());

                        div()
                            .id(SharedString::from(format!("search-res-{}", msg.id)))
                            .p_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if !channel_id.is_empty() {
                                        this.select_channel(channel_id.clone(), cx);
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::color(palette.accent))
                                            .child(format!("{author} · {channel_name}")),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme::color(palette.text_muted))
                                            .child(ts),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::color(palette.text_primary))
                                    .child(body),
                            )
                    })),
            )
    }
}
