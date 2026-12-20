use std::time::{SystemTime, UNIX_EPOCH};

use buzz_app_core::client::{group_reminders, LongFormNoteOptions, ProfileField, ReminderTarget};
use gpui::{div, prelude::*, px, ClipboardItem, Context, FontWeight, MouseButton, SharedString};
use nostr::{PublicKey, ToBech32};

use crate::app::{ActiveScreen, BuzzDesktop, DesktopFeedFilter, RepoTab};
use crate::state::{
    format_pubkey_label, format_timestamp, parse_diff_lines, render_message_text, short_id,
    DiffLineKind,
};
use crate::theme;

impl BuzzDesktop {
    pub fn render_screen_body(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        match self.active_screen {
            ActiveScreen::Feed => self.render_feed_screen(cx).into_any_element(),
            ActiveScreen::Pulse => self.render_pulse_screen(cx).into_any_element(),
            ActiveScreen::Workflows => self.render_workflows_screen(cx).into_any_element(),
            ActiveScreen::Projects => self.render_projects_screen(cx).into_any_element(),
            ActiveScreen::Notes => self.render_notes_screen(cx).into_any_element(),
            ActiveScreen::Reminders => self.render_reminders_screen(cx).into_any_element(),
            ActiveScreen::Profile => self.render_profile_screen(cx).into_any_element(),
            ActiveScreen::Channels => div().into_any_element(),
        }
    }

    fn render_screen_header(
        &self,
        title: &'static str,
        subtitle: String,
        on_refresh: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = theme::current(cx);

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
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::color(palette.text_primary))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_muted))
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("refresh-{title}")))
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
                        cx.listener(move |this, _, _, cx| on_refresh(this, cx)),
                    )
                    .child("↻ Refresh"),
            )
    }

    fn render_feed_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let active_filter = self.feed_filter;
        let items = self.feed_messages.clone();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                self.render_screen_header(
                    "Feed Inbox",
                    "Mentions, approvals, activity, and agent updates across your workspace"
                        .to_string(),
                    |this, cx| this.load_feed(cx),
                    cx,
                ),
            )
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .gap_2()
                    .children(DesktopFeedFilter::ALL.iter().copied().map(|filter| {
                        let active = filter == active_filter;
                        div()
                            .id(SharedString::from(format!("feed-tab-{}", filter.label())))
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(if active {
                                theme::color(palette.accent)
                            } else {
                                theme::color(palette.bg_surface)
                            })
                            .text_color(if active {
                                theme::color(palette.accent_text)
                            } else {
                                theme::color(palette.text_secondary)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.feed_filter = filter;
                                    this.load_feed(cx);
                                }),
                            )
                            .child(filter.label())
                    })),
            )
            .child(
                div()
                    .id("feed-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(self.feed_loading, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Loading feed…"),
                        )
                    })
                    .when(!self.feed_loading && items.is_empty(), |el| {
                        el.child(
                            div()
                                .py_8()
                                .text_sm()
                                .text_color(theme::color(palette.text_muted))
                                .child("No items in this inbox view."),
                        )
                    })
                    .children(items.into_iter().map(|msg| {
                        let author = format_pubkey_label(&msg.pubkey, &self.profiles);
                        let ts = format_timestamp(msg.created_at);
                        let body = render_message_text(&msg, &self.profiles);
                        let channel_id = msg.channel_id.clone();
                        let channel_label = self
                            .channels
                            .iter()
                            .find(|c| c.id == channel_id)
                            .map(|c| format!("#{}", c.name))
                            .unwrap_or_else(|| short_id(&channel_id));

                        div()
                            .id(SharedString::from(format!("feed-item-{}", msg.id)))
                            .p_3()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_sidebar))
                            .hover(|s| s.bg(theme::color(palette.bg_surface)))
                            .border_1()
                            .border_color(theme::color(palette.border))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if !channel_id.is_empty() {
                                        this.active_screen = ActiveScreen::Channels;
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
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme::color(palette.text_primary))
                                                    .child(author),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .py(px(1.0))
                                                    .rounded_sm()
                                                    .bg(theme::color(palette.accent_soft))
                                                    .text_color(theme::color(palette.accent))
                                                    .child(channel_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme::color(palette.text_muted))
                                            .child(ts),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::color(palette.text_secondary))
                                    .child(body),
                            )
                    })),
            )
    }

    fn render_pulse_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let mine_only = self.pulse_mine_only;
        let notes = self.pulse_messages.clone();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Pulse",
                "Short-form Nostr notes from your contacts and agents".to_string(),
                |this, cx| this.load_pulse(cx),
                cx,
            ))
            .child(
                div()
                    .p_4()
                    .border_b_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("pulse-people")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(if !mine_only {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .text_color(if !mine_only {
                                        theme::color(palette.accent_text)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.pulse_mine_only = false;
                                            this.load_pulse(cx);
                                        }),
                                    )
                                    .child("People & Contacts"),
                            )
                            .child(
                                div()
                                    .id("pulse-mine")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .bg(if mine_only {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.bg_surface)
                                    })
                                    .text_color(if mine_only {
                                        theme::color(palette.accent_text)
                                    } else {
                                        theme::color(palette.text_secondary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.pulse_mine_only = true;
                                            this.load_pulse(cx);
                                        }),
                                    )
                                    .child("My Notes"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(self.pulse_composer.clone()))
                            .child(
                                div()
                                    .id("pulse-publish-btn")
                                    .px_4()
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
                                            this.publish_pulse_note(cx);
                                        }),
                                    )
                                    .child("Post"),
                            ),
                    ),
            )
            .child(
                div()
                    .id("pulse-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(self.pulse_loading, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Loading Pulse timeline…"),
                        )
                    })
                    .when(!self.pulse_loading && notes.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(theme::color(palette.text_muted))
                                .child("No Pulse notes yet."),
                        )
                    })
                    .children(notes.into_iter().map(|msg| {
                        let author = format_pubkey_label(&msg.pubkey, &self.profiles);
                        let ts = format_timestamp(msg.created_at);
                        let id = msg.id.clone();

                        div()
                            .p_3()
                            .rounded_lg()
                            .bg(theme::color(palette.bg_sidebar))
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
                                            .child(
                                                div()
                                                    .size(px(26.0))
                                                    .rounded_full()
                                                    .bg(theme::avatar_color(&msg.pubkey))
                                                    .text_xs()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme::color(palette.accent_text))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(theme::initials(&author)),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme::color(palette.text_primary))
                                                    .child(author),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_muted))
                                            .child(ts),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::color(palette.text_primary))
                                    .child(msg.content),
                            )
                            .child(
                                div().flex().gap_2().child(
                                    div()
                                        .id(SharedString::from(format!("pulse-like-{id}")))
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(theme::color(palette.bg_surface))
                                        .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                        .text_xs()
                                        .text_color(theme::color(palette.text_secondary))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_reaction(
                                                    id.clone(),
                                                    "+".to_string(),
                                                    cx,
                                                );
                                            }),
                                        )
                                        .child("♥ Like"),
                                ),
                            )
                    })),
            )
    }

    fn render_workflows_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let channel_label = self
            .active_channel()
            .map(|c| format!("#{}", c.name))
            .unwrap_or_else(|| "no active channel".to_string());
        let workflows = self.workflows.clone();
        let selected_id = self.selected_workflow_id.clone();
        let selected_workflow = selected_id
            .as_deref()
            .and_then(|id| workflows.iter().find(|w| w.workflow_id == id))
            .cloned();
        let runs = self.workflow_runs.clone();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Workflows",
                format!("Automation definitions and runs for {channel_label}"),
                |this, cx| this.load_workflows(cx),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("wf-list-scroll")
                            .w(px(280.0))
                            .border_r_1()
                            .border_color(theme::color(palette.border))
                            .overflow_y_scroll()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(self.workflows_loading, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("Loading workflows…"),
                                )
                            })
                            .when(!self.workflows_loading && workflows.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("No workflows defined in this channel."),
                                )
                            })
                            .children(workflows.into_iter().map(|wf| {
                                let wf_id = wf.workflow_id.clone();
                                let trigger_id = wf_id.clone();
                                let active = selected_id.as_deref() == Some(wf_id.as_str());
                                let title = wf
                                    .content
                                    .lines()
                                    .find_map(|l| l.strip_prefix("name:"))
                                    .map(|s| s.trim().trim_matches('"').to_string())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| short_id(&wf.workflow_id));

                                div()
                                    .id(SharedString::from(format!("wf-{wf_id}")))
                                    .p_3()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .bg(if active {
                                        theme::color(palette.accent_soft)
                                    } else {
                                        theme::color(palette.bg_sidebar)
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.border)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.select_workflow(wf_id.clone(), cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme::color(palette.text_primary))
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::color(palette.text_muted))
                                                    .child(short_id(&wf.workflow_id)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "wf-trigger-{trigger_id}"
                                            )))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(theme::color(palette.accent))
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.accent_text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.trigger_workflow(trigger_id.clone(), cx);
                                                }),
                                            )
                                            .child("Run"),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .id("wf-detail-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .when_some(selected_workflow, |el, wf| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme::color(palette.text_muted))
                                                .child("DEFINITION"),
                                        )
                                        .child(
                                            div()
                                                .p_3()
                                                .rounded_lg()
                                                .bg(theme::color(palette.bg_code))
                                                .border_1()
                                                .border_color(theme::color(palette.border))
                                                .text_xs()
                                                .text_color(theme::color(palette.text_primary))
                                                .child(wf.content),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme::color(palette.text_muted))
                                                .child("RECENT RUNS"),
                                        )
                                        .when(runs.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::color(palette.text_muted))
                                                    .child("No recorded runs yet."),
                                            )
                                        })
                                        .children(runs.into_iter().map(|run| {
                                            let badge_color =
                                                match run.status.to_ascii_lowercase().as_str() {
                                                    "completed" => palette.success,
                                                    "failed" | "cancelled" => palette.danger,
                                                    "started" | "triggered" => palette.info,
                                                    _ => palette.warning,
                                                };
                                            div()
                                                .p_3()
                                                .rounded_lg()
                                                .bg(theme::color(palette.bg_sidebar))
                                                .border_1()
                                                .border_color(theme::color(palette.border))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(theme::color(
                                                                    badge_color,
                                                                ))
                                                                .child(format!(
                                                                    "{} · {}",
                                                                    run.status,
                                                                    run.step_id.unwrap_or_else(
                                                                        || short_id(&run.run_id)
                                                                    )
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(theme::color(
                                                                    palette.text_muted,
                                                                ))
                                                                .child(format_timestamp(
                                                                    run.created_at,
                                                                )),
                                                        ),
                                                )
                                                .when_some(run.error, |el, err| {
                                                    el.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.danger,
                                                            ))
                                                            .child(err),
                                                    )
                                                })
                                        })),
                                )
                            })
                            .when(self.selected_workflow_id.is_none(), |el| {
                                el.child(
                                    div()
                                        .text_sm()
                                        .text_color(theme::color(palette.text_muted))
                                        .child(
                                            "Select a workflow to inspect its definition and runs.",
                                        ),
                                )
                            }),
                    ),
            )
    }

    fn render_projects_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let repos = self.repos.clone();
        let selected_id = self.selected_repo_id.clone();
        let active_tab = self.repo_tab;

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Projects & Git Repos",
                "NIP-34 repositories, issues, pull requests, and patches".to_string(),
                |this, cx| this.load_repos(cx),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("repos-list-scroll")
                            .w(px(260.0))
                            .border_r_1()
                            .border_color(theme::color(palette.border))
                            .overflow_y_scroll()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(self.repos_loading, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("Loading repositories…"),
                                )
                            })
                            .when(!self.repos_loading && repos.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("No repositories announced yet."),
                                )
                            })
                            .children(repos.into_iter().map(|repo| {
                                let dtag = repo.dtag.clone();
                                let owner = repo.owner.clone();
                                let active = selected_id.as_deref() == Some(dtag.as_str());
                                let title = if repo.name.trim().is_empty() {
                                    repo.dtag.clone()
                                } else {
                                    repo.name.clone()
                                };
                                div()
                                    .id(SharedString::from(format!("repo-{dtag}")))
                                    .p_3()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .bg(if active {
                                        theme::color(palette.accent_soft)
                                    } else {
                                        theme::color(palette.bg_sidebar)
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.border)
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.select_repo(owner.clone(), dtag.clone(), cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child(title),
                                    )
                                    .when(!repo.description.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(theme::color(palette.text_muted))
                                                .child(repo.description),
                                        )
                                    })
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(theme::color(palette.border))
                                    .flex()
                                    .gap_2()
                                    .children(
                                        [
                                            (
                                                RepoTab::PullRequests,
                                                format!("Pull Requests ({})", self.repo_prs.len()),
                                            ),
                                            (
                                                RepoTab::Issues,
                                                format!("Issues ({})", self.repo_issues.len()),
                                            ),
                                            (
                                                RepoTab::Patches,
                                                format!("Patches ({})", self.repo_patches.len()),
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(tab, label)| {
                                                let active = tab == active_tab;
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "repo-tab-{tab:?}"
                                                    )))
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .bg(if active {
                                                        theme::color(palette.accent)
                                                    } else {
                                                        theme::color(palette.bg_surface)
                                                    })
                                                    .text_color(if active {
                                                        theme::color(palette.accent_text)
                                                    } else {
                                                        theme::color(palette.text_secondary)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.repo_tab = tab;
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(label)
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("repo-detail-scroll")
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(match active_tab {
                                        RepoTab::PullRequests => div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .when(self.repo_prs.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme::color(
                                                            palette.text_muted,
                                                        ))
                                                        .child("No pull requests found."),
                                                )
                                            })
                                            .children(self.repo_prs.iter().map(|pr| {
                                                let status_color = match pr.status.as_str() {
                                                    "merged" => palette.accent,
                                                    "open" => palette.success,
                                                    "closed" => palette.danger,
                                                    _ => palette.warning,
                                                };
                                                div()
                                                    .p_3()
                                                    .rounded_lg()
                                                    .bg(theme::color(palette.bg_sidebar))
                                                    .border_1()
                                                    .border_color(theme::color(palette.border))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(theme::color(
                                                                        palette.text_primary,
                                                                    ))
                                                                    .child(pr.title.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .px_2()
                                                                    .py(px(1.0))
                                                                    .rounded_full()
                                                                    .bg(theme::color(
                                                                        palette.bg_surface,
                                                                    ))
                                                                    .text_xs()
                                                                    .text_color(theme::color(
                                                                        status_color,
                                                                    ))
                                                                    .child(pr.status.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .child(format!(
                                                                "{} · {} ✓ / {} ✗ · {}",
                                                                format_pubkey_label(
                                                                    &pr.author,
                                                                    &self.profiles
                                                                ),
                                                                pr.approval_count,
                                                                pr.change_request_count,
                                                                short_id(&pr.commit)
                                                            )),
                                                    )
                                                    .when(!pr.content.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(theme::color(
                                                                    palette.text_secondary,
                                                                ))
                                                                .child(pr.content.clone()),
                                                        )
                                                    })
                                            }))
                                            .into_any_element(),
                                        RepoTab::Issues => div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .when(self.repo_issues.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme::color(
                                                            palette.text_muted,
                                                        ))
                                                        .child("No issues found."),
                                                )
                                            })
                                            .children(self.repo_issues.iter().map(|issue| {
                                                div()
                                                    .p_3()
                                                    .rounded_lg()
                                                    .bg(theme::color(palette.bg_sidebar))
                                                    .border_1()
                                                    .border_color(theme::color(palette.border))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(theme::color(
                                                                palette.text_primary,
                                                            ))
                                                            .child(issue.title.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_muted,
                                                            ))
                                                            .child(format_pubkey_label(
                                                                &issue.author,
                                                                &self.profiles,
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::color(
                                                                palette.text_secondary,
                                                            ))
                                                            .child(issue.content.clone()),
                                                    )
                                            }))
                                            .into_any_element(),
                                        RepoTab::Patches => div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .when(self.repo_patches.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme::color(
                                                            palette.text_muted,
                                                        ))
                                                        .child("No patches found."),
                                                )
                                            })
                                            .children(self.repo_patches.iter().map(|patch| {
                                                let lines = parse_diff_lines(&patch.content);
                                                div()
                                                    .p_3()
                                                    .rounded_lg()
                                                    .bg(theme::color(palette.bg_code))
                                                    .border_1()
                                                    .border_color(theme::color(palette.border))
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(theme::color(
                                                                palette.accent,
                                                            ))
                                                            .child(format!(
                                                                "Patch {} by {}",
                                                                short_id(&patch.id),
                                                                format_pubkey_label(
                                                                    &patch.author,
                                                                    &self.profiles
                                                                )
                                                            )),
                                                    )
                                                    .children(lines.into_iter().take(40).map(
                                                        |line| {
                                                            let (bg, fg) = match line.kind {
                                                                DiffLineKind::Added => (
                                                                    Some(palette.diff_add_bg),
                                                                    palette.diff_add_fg,
                                                                ),
                                                                DiffLineKind::Removed => (
                                                                    Some(palette.diff_del_bg),
                                                                    palette.diff_del_fg,
                                                                ),
                                                                DiffLineKind::Hunk => {
                                                                    (None, palette.info)
                                                                }
                                                                DiffLineKind::Context => {
                                                                    (None, palette.text_secondary)
                                                                }
                                                            };
                                                            div()
                                                                .px_1()
                                                                .when_some(bg, |el, hex| {
                                                                    el.bg(theme::color(hex))
                                                                })
                                                                .text_xs()
                                                                .text_color(theme::color(fg))
                                                                .child(line.text)
                                                        },
                                                    ))
                                            }))
                                            .into_any_element(),
                                    }),
                            ),
                    ),
            )
    }

    fn render_notes_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let notes = self.notes.clone();
        let selected_slug = self.selected_note_slug.clone();
        let selected_note = selected_slug
            .as_deref()
            .and_then(|slug| notes.iter().find(|n| n.slug == slug))
            .cloned();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Long-Form Notes",
                "NIP-23 documents and wiki notes stored on your relay".to_string(),
                |this, cx| this.load_notes(cx),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("notes-list-scroll")
                            .w(px(270.0))
                            .border_r_1()
                            .border_color(theme::color(palette.border))
                            .overflow_y_scroll()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("notes-toggle-scope")
                                            .flex_1()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .text_xs()
                                            .text_center()
                                            .text_color(theme::color(palette.text_secondary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.notes_mine_only = !this.notes_mine_only;
                                                    this.load_notes(cx);
                                                }),
                                            )
                                            .child(if self.notes_mine_only {
                                                "Showing: Mine"
                                            } else {
                                                "Showing: All"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("notes-new-btn")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.accent))
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.accent_text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.selected_note_slug = None;
                                                    this.note_slug_input
                                                        .update(cx, |i, cx| i.clear(cx));
                                                    this.note_title_input
                                                        .update(cx, |i, cx| i.clear(cx));
                                                    this.note_body_input
                                                        .update(cx, |i, cx| i.clear(cx));
                                                    cx.notify();
                                                }),
                                            )
                                            .child("+ New"),
                                    ),
                            )
                            .when(self.notes_loading, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("Loading notes…"),
                                )
                            })
                            .children(notes.into_iter().map(|note| {
                                let slug = note.slug.clone();
                                let active = selected_slug.as_deref() == Some(slug.as_str());
                                let title = if note.title.trim().is_empty() {
                                    note.slug.clone()
                                } else {
                                    note.title.clone()
                                };
                                let title_for_edit = note.title.clone();
                                let body_for_edit = note.content.clone();
                                div()
                                    .id(SharedString::from(format!("note-{slug}")))
                                    .p_2()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(if active {
                                        theme::color(palette.accent_soft)
                                    } else {
                                        theme::color(palette.bg_sidebar)
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        theme::color(palette.accent)
                                    } else {
                                        theme::color(palette.border)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.selected_note_slug = Some(slug.clone());
                                            this.note_slug_input.update(cx, |i, cx| {
                                                i.set_text(slug.clone(), cx);
                                            });
                                            this.note_title_input.update(cx, |i, cx| {
                                                i.set_text(title_for_edit.clone(), cx);
                                            });
                                            this.note_body_input.update(cx, |i, cx| {
                                                i.set_text(body_for_edit.clone(), cx);
                                            });
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_muted))
                                            .child(note.slug),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .id("note-editor-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.text_muted))
                                    .child("SLUG"),
                            )
                            .child(self.note_slug_input.clone())
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.text_muted))
                                    .child("TITLE"),
                            )
                            .child(self.note_title_input.clone())
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.text_muted))
                                    .child("CONTENT (MARKDOWN)"),
                            )
                            .child(self.note_body_input.clone())
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("save-note-btn")
                                            .px_4()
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
                                                    let slug = this
                                                        .note_slug_input
                                                        .read(cx)
                                                        .text()
                                                        .trim()
                                                        .to_string();
                                                    let title = this
                                                        .note_title_input
                                                        .read(cx)
                                                        .text()
                                                        .trim()
                                                        .to_string();
                                                    let content = this
                                                        .note_body_input
                                                        .read(cx)
                                                        .text()
                                                        .to_string();
                                                    if slug.is_empty() {
                                                        this.banner_error = Some(
                                                            "Note slug is required.".to_string(),
                                                        );
                                                        cx.notify();
                                                        return;
                                                    }
                                                    this.save_note(
                                                        LongFormNoteOptions {
                                                            name: slug,
                                                            title,
                                                            summary: String::new(),
                                                            tags: Vec::new(),
                                                            content,
                                                        },
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child("Save Note"),
                                    )
                                    .when_some(selected_note, |el, note| {
                                        let del_slug = note.slug;
                                        el.child(
                                            div()
                                                .id("delete-note-btn")
                                                .px_3()
                                                .py_2()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(theme::color(palette.danger).opacity(0.18))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::color(palette.danger))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.delete_note(del_slug.clone(), cx);
                                                    }),
                                                )
                                                .child("Delete"),
                                        )
                                    }),
                            ),
                    ),
            )
    }

    fn render_reminders_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let groups = group_reminders(&self.reminders, now);

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Reminders",
                "Encrypted personal reminders synced across Buzz clients".to_string(),
                |this, cx| this.load_reminders(cx),
                cx,
            ))
            .child(
                div()
                    .p_4()
                    .border_b_1()
                    .border_color(theme::color(palette.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(self.reminder_note_input.clone()))
                    .child(div().w(px(140.0)).child(self.reminder_delay_input.clone()))
                    .child(
                        div()
                            .id("create-reminder-btn")
                            .px_4()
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
                                    this.submit_create_reminder(cx);
                                }),
                            )
                            .child("Add Reminder"),
                    ),
            )
            .child(
                div()
                    .id("reminders-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(self.reminders_loading, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("Loading reminders…"),
                        )
                    })
                    .when(!self.reminders_loading && groups.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(theme::color(palette.text_muted))
                                .child("No active reminders."),
                        )
                    })
                    .children(groups.into_iter().map(|group| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.accent))
                                    .child(group.label.to_ascii_uppercase()),
                            )
                            .children(group.reminders.into_iter().map(|rem| {
                                let rem_done = rem.clone();
                                let rem_cancel = rem.clone();
                                let note_text = rem
                                    .content
                                    .note
                                    .clone()
                                    .or_else(|| {
                                        rem.content.target.as_ref().map(|t| t.preview.clone())
                                    })
                                    .unwrap_or_else(|| "Reminder".to_string());
                                let due = rem
                                    .not_before
                                    .map(format_timestamp)
                                    .unwrap_or_else(|| "anytime".to_string());

                                div()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(theme::color(palette.bg_sidebar))
                                    .border_1()
                                    .border_color(theme::color(palette.border))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(theme::color(palette.text_primary))
                                                    .child(note_text),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::color(palette.text_muted))
                                                    .child(format!("Due: {due}")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "rem-done-{}",
                                                        rem.id
                                                    )))
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(theme::color(palette.success).opacity(0.2))
                                                    .text_xs()
                                                    .text_color(theme::color(palette.success))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.complete_reminder(
                                                                rem_done.clone(),
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("Done"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "rem-cancel-{}",
                                                        rem.id
                                                    )))
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(theme::color(palette.danger).opacity(0.18))
                                                    .text_xs()
                                                    .text_color(theme::color(palette.danger))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.cancel_reminder(
                                                                rem_cancel.clone(),
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("Cancel"),
                                            ),
                                    )
                            }))
                    })),
            )
    }

    fn render_profile_screen(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let own_npub = self
            .own_pubkey_hex()
            .and_then(|hex| PublicKey::from_hex(&hex).ok())
            .map(|pk| {
                let Ok(npub) = pk.to_bech32();
                npub
            })
            .unwrap_or_else(|| "Unavailable".to_string());
        let npub_for_copy = own_npub.clone();
        let contacts = self.contacts.clone();
        let reports = self.moderation_reports.clone();

        div()
            .flex_1()
            .h_full()
            .bg(theme::color(palette.bg_main))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_screen_header(
                "Profile, Contacts & Moderation",
                format!(
                    "Theme: {} · Identity shared with buzz-tui",
                    palette.mode.label()
                ),
                |this, cx| this.load_profile_view(cx),
                cx,
            ))
            .child(
                div()
                    .id("profile-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .p_4()
                            .rounded_xl()
                            .bg(theme::color(palette.bg_sidebar))
                            .border_1()
                            .border_color(theme::color(palette.border))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .child("Identity & Profile"),
                                    )
                                    .child(
                                        div()
                                            .id("copy-own-npub")
                                            .px_3()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .text_xs()
                                            .text_color(theme::color(palette.accent))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(
                                                            npub_for_copy.clone(),
                                                        ),
                                                    );
                                                    this.banner_notice =
                                                        Some("Copied npub".to_string());
                                                    cx.notify();
                                                }),
                                            )
                                            .child("Copy npub"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::color(palette.text_muted))
                                    .child(own_npub),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().flex_1().child(self.profile_name_input.clone()))
                                    .child(
                                        div()
                                            .id("save-profile-name")
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.accent))
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.accent_text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    let val = this
                                                        .profile_name_input
                                                        .read(cx)
                                                        .text()
                                                        .trim()
                                                        .to_string();
                                                    this.update_profile_field(
                                                        ProfileField::DisplayName,
                                                        val,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child("Save Name"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().flex_1().child(self.profile_about_input.clone()))
                                    .child(
                                        div()
                                            .id("save-profile-about")
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.accent))
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::color(palette.accent_text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    let val = this
                                                        .profile_about_input
                                                        .read(cx)
                                                        .text()
                                                        .trim()
                                                        .to_string();
                                                    this.update_profile_field(
                                                        ProfileField::About,
                                                        val,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child("Save Bio"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().w(px(72.0)).child(self.status_emoji_input.clone()))
                                    .child(div().flex_1().child(self.status_text_input.clone()))
                                    .child(
                                        div()
                                            .id("save-user-status")
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::color(palette.text_primary))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.save_user_status(cx);
                                                }),
                                            )
                                            .child("Set Status"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p_4()
                            .rounded_xl()
                            .bg(theme::color(palette.bg_sidebar))
                            .border_1()
                            .border_color(theme::color(palette.border))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.text_primary))
                                    .child(format!("Contacts ({})", contacts.len())),
                            )
                            .when(contacts.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("No contacts in your Nostr contact list."),
                                )
                            })
                            .children(contacts.into_iter().take(20).map(|contact| {
                                let pk = contact.pubkey.clone();
                                let label = if !contact.petname.trim().is_empty() {
                                    contact.petname
                                } else {
                                    format_pubkey_label(&pk, &self.profiles)
                                };
                                div()
                                    .py_1()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_primary))
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("contact-dm-{pk}")))
                                            .px_2()
                                            .py(px(1.0))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .text_xs()
                                            .text_color(theme::color(palette.accent))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.active_screen = ActiveScreen::Channels;
                                                    this.open_dm_with(pk.clone(), cx);
                                                }),
                                            )
                                            .child("DM"),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .p_4()
                            .rounded_xl()
                            .bg(theme::color(palette.bg_sidebar))
                            .border_1()
                            .border_color(theme::color(palette.border))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::color(palette.text_primary))
                                    .child(format!("Moderation Reports ({})", reports.len())),
                            )
                            .when(reports.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::color(palette.text_muted))
                                        .child("No open moderation reports."),
                                )
                            })
                            .children(reports.into_iter().map(|rep| {
                                let rep_id = rep.id.clone();
                                div()
                                    .p_2()
                                    .rounded_md()
                                    .bg(theme::color(palette.bg_main))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme::color(palette.text_secondary))
                                            .child(format!(
                                                "[{}] {} — {}",
                                                rep.report_type,
                                                rep.status,
                                                rep.note.unwrap_or_default()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("dismiss-rep-{rep_id}")))
                                            .px_2()
                                            .py_1()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(theme::color(palette.bg_surface))
                                            .text_xs()
                                            .text_color(theme::color(palette.danger))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.dismiss_moderation_report(
                                                        rep_id.clone(),
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child("Dismiss"),
                                    )
                            })),
                    ),
            )
    }

    pub fn parse_reminder_delay_secs(raw: &str) -> Option<u64> {
        let trimmed = raw.trim().trim_start_matches('+');
        if trimmed.is_empty() {
            return Some(3600);
        }
        if let Some(mins) = trimmed.strip_suffix('m') {
            return mins.parse::<u64>().ok().map(|v| v * 60);
        }
        if let Some(hours) = trimmed.strip_suffix('h') {
            return hours.parse::<u64>().ok().map(|v| v * 3600);
        }
        if let Some(days) = trimmed.strip_suffix('d') {
            return days.parse::<u64>().ok().map(|v| v * 86_400);
        }
        trimmed.parse::<u64>().ok()
    }

    pub fn build_default_reminder_target(&self) -> ReminderTarget {
        ReminderTarget {
            event_id: self
                .messages
                .last()
                .map(|m| m.id.clone())
                .unwrap_or_default(),
            channel_id: self.active_channel_id.clone().unwrap_or_default(),
            preview: self
                .active_channel()
                .map(|c| format!("#{}", c.name))
                .unwrap_or_else(|| "Workspace".to_string()),
            author_pubkey: self.own_pubkey_hex().unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_reminder_delays() {
        assert_eq!(BuzzDesktop::parse_reminder_delay_secs("+15m"), Some(900));
        assert_eq!(BuzzDesktop::parse_reminder_delay_secs("2h"), Some(7200));
        assert_eq!(BuzzDesktop::parse_reminder_delay_secs("+1d"), Some(86_400));
        assert_eq!(BuzzDesktop::parse_reminder_delay_secs(""), Some(3600));
        assert_eq!(BuzzDesktop::parse_reminder_delay_secs("bad"), None);
    }
}
