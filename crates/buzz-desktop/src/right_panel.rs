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
            RightPanel::Canvas => "Channel Canvas",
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
                RightPanel::Canvas => self.render_canvas_panel_body(cx).into_any_element(),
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
        let own_pk = self.own_pubkey_hex();
        let selected_mem_agent = self.selected_memory_agent.clone();
        let mem_entries = self.agent_memory_entries.clone();
        let mem_body = self.selected_memory_body.clone();
        let turn_metrics = self.agent_turn_metrics.clone();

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
                let mem_pubkey = agent.pubkey.clone();
                let owned_by_me = own_pk.is_some() && agent.owner_pubkey == own_pk;
                let latest_metric = turn_metrics
                    .iter()
                    .find(|m| m.agent_pubkey == agent.pubkey)
                    .cloned();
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
                                    .flex()
                                    .gap_1()
                                    .when(owned_by_me, |el| {
                                        el.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "mem-agent-{}",
                                                    agent.pubkey
                                                )))
                                                .px_2()
                                                .py(px(2.0))
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(theme::color(palette.bg_input))
                                                .hover(|s| {
                                                    s.bg(theme::color(palette.bg_surface_hover))
                                                })
                                                .text_xs()
                                                .text_color(theme::color(palette.info))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.load_agent_memory(
                                                            mem_pubkey.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child("Memory"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "dm-agent-{}",
                                                agent.pubkey
                                            )))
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
                    .when_some(latest_metric, |el, metric| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.info))
                                .child(format!(
                                    "Last turn: {} tokens · ${:.4} · {}",
                                    metric.total_tokens.unwrap_or(0),
                                    metric.cost_usd.unwrap_or(0.0),
                                    metric.stop_reason.unwrap_or_else(|| "ok".to_string())
                                )),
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
            .when_some(selected_mem_agent, |el, agent_pk| {
                el.child(
                    div()
                        .mt_2()
                        .p_3()
                        .rounded_lg()
                        .bg(theme::color(palette.bg_code))
                        .border_1()
                        .border_color(theme::color(palette.border_strong))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::color(palette.accent))
                                .child("DECRYPTED AGENT MEMORY (READ-ONLY)"),
                        )
                        .when(mem_entries.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(theme::color(palette.text_muted))
                                    .child("No engram memory entries found."),
                            )
                        })
                        .children(mem_entries.into_iter().map(|entry| {
                            let pk = agent_pk.clone();
                            let slug = entry.slug.clone();
                            div()
                                .id(SharedString::from(format!("mem-slug-{slug}")))
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(theme::color(palette.bg_surface))
                                .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                .text_xs()
                                .text_color(theme::color(palette.text_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.load_agent_memory_body(pk.clone(), slug.clone(), cx);
                                    }),
                                )
                                .child(entry.slug)
                        }))
                        .when_some(mem_body, |el, (slug, body)| {
                            el.child(
                                div()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(theme::color(palette.border))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.info))
                                            .child(slug),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_secondary))
                                            .child(body),
                                    ),
                            )
                        }),
                )
            })
    }

    fn render_canvas_panel_body(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let content = self
            .active_canvas
            .as_ref()
            .and_then(|c| c.content.clone())
            .unwrap_or_default();

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .p_3()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_muted))
                            .child("Shared markdown document for this channel"),
                    )
                    .child(
                        div()
                            .id("canvas-edit-toggle")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .text_xs()
                            .text_color(theme::color(palette.accent))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.canvas_editing = !this.canvas_editing;
                                    if this.canvas_editing {
                                        let current = this
                                            .active_canvas
                                            .as_ref()
                                            .and_then(|c| c.content.clone())
                                            .unwrap_or_default();
                                        this.canvas_editor
                                            .update(cx, |i, cx| i.set_text(current, cx));
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(if self.canvas_editing {
                                "Preview"
                            } else {
                                "Edit"
                            }),
                    ),
            )
            .child(if self.canvas_editing {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.canvas_editor.clone())
                    .child(
                        div()
                            .id("save-canvas-btn")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.accent))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.accent_text))
                            .text_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.save_canvas(cx);
                                }),
                            )
                            .child("Save Canvas"),
                    )
                    .into_any_element()
            } else {
                div()
                    .id("canvas-preview-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_lg()
                    .bg(theme::color(palette.bg_main))
                    .border_1()
                    .border_color(theme::color(palette.border))
                    .text_sm()
                    .text_color(if content.is_empty() {
                        theme::color(palette.text_muted)
                    } else {
                        theme::color(palette.text_primary)
                    })
                    .child(if self.canvas_loading {
                        "Loading canvas…".to_string()
                    } else if content.is_empty() {
                        "This channel has no canvas yet. Click Edit to write one.".to_string()
                    } else {
                        content
                    })
                    .into_any_element()
            })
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
