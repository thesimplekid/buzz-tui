use buzz_app_core::client::ConversationKind;
use gpui::{div, prelude::*, px, Context, FontWeight, MouseButton, SharedString};

use crate::app::{ActiveModal, BuzzDesktop};
use crate::state::{channel_display_name, format_pubkey_label};
use crate::theme;

impl BuzzDesktop {
    pub fn render_modal_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let card = match self.modal {
            ActiveModal::QuickSwitcher => self.render_quick_switcher_modal(cx).into_any_element(),
            ActiveModal::CreateChannel => self.render_create_channel_modal(cx).into_any_element(),
            ActiveModal::NewDm => self.render_new_dm_modal(cx).into_any_element(),
            ActiveModal::AddWorkspace => self.render_add_workspace_modal(cx).into_any_element(),
            ActiveModal::AttachFile => self.render_attach_file_modal(cx).into_any_element(),
            ActiveModal::None => div().into_any_element(),
        };

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::color(palette.bg_modal_backdrop).opacity(0.72))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_modal(cx);
                }),
            )
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(card),
            )
    }

    fn render_quick_switcher_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let query = self
            .quick_switcher_input
            .read(cx)
            .text()
            .trim()
            .to_ascii_lowercase();
        let own_pk = self.own_pubkey_hex();
        let matches: Vec<_> = self
            .channels
            .iter()
            .filter(|c| !c.archived)
            .filter(|c| {
                query.is_empty()
                    || channel_display_name(c, own_pk.as_deref(), &self.profiles)
                        .to_ascii_lowercase()
                        .contains(&query)
            })
            .take(12)
            .cloned()
            .collect();

        div()
            .w(px(500.0))
            .bg(theme::color(palette.bg_sidebar))
            .border_1()
            .border_color(theme::color(palette.border_strong))
            .rounded_xl()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::color(palette.text_primary))
                    .child("Quick Switcher"),
            )
            .child(self.quick_switcher_input.clone())
            .child(
                div()
                    .id("quick-switcher-list")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .when(matches.is_empty(), |el| {
                        el.child(
                            div()
                                .py_3()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("No matching channels."),
                        )
                    })
                    .children(matches.into_iter().map(|channel| {
                        let id = channel.id.clone();
                        let prefix = if channel.kind == ConversationKind::DirectMessage {
                            "@"
                        } else {
                            "#"
                        };
                        let label =
                            channel_display_name(&channel, own_pk.as_deref(), &self.profiles);

                        div()
                            .id(SharedString::from(format!("qs-{id}")))
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                            .flex()
                            .items_center()
                            .gap_2()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.close_modal(cx);
                                    this.select_channel(id.clone(), cx);
                                }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::color(palette.accent))
                                    .child(prefix),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::color(palette.text_primary))
                                    .child(label),
                            )
                    })),
            )
    }

    fn render_create_channel_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let is_private = self.create_channel_is_private;
        let is_forum = self.create_channel_is_forum;

        div()
            .w(px(460.0))
            .bg(theme::color(palette.bg_sidebar))
            .border_1()
            .border_color(theme::color(palette.border_strong))
            .rounded_xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::color(palette.text_primary))
                    .child("Create Channel"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .child("Channel Name"),
                    )
                    .child(self.create_channel_name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .child("Description"),
                    )
                    .child(self.create_channel_desc.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .id("toggle-private")
                            .flex_1()
                            .py_2()
                            .px_3()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .text_center()
                            .bg(if is_private {
                                theme::color(palette.accent_soft)
                            } else {
                                theme::color(palette.bg_surface)
                            })
                            .border_1()
                            .border_color(if is_private {
                                theme::color(palette.accent)
                            } else {
                                theme::color(palette.border)
                            })
                            .text_color(theme::color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.create_channel_is_private =
                                        !this.create_channel_is_private;
                                    cx.notify();
                                }),
                            )
                            .child(if is_private {
                                "Visibility: Private"
                            } else {
                                "Visibility: Open"
                            }),
                    )
                    .child(
                        div()
                            .id("toggle-forum")
                            .flex_1()
                            .py_2()
                            .px_3()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .text_center()
                            .bg(if is_forum {
                                theme::color(palette.accent_soft)
                            } else {
                                theme::color(palette.bg_surface)
                            })
                            .border_1()
                            .border_color(if is_forum {
                                theme::color(palette.accent)
                            } else {
                                theme::color(palette.border)
                            })
                            .text_color(theme::color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.create_channel_is_forum = !this.create_channel_is_forum;
                                    cx.notify();
                                }),
                            )
                            .child(if is_forum {
                                "Type: Forum"
                            } else {
                                "Type: Stream"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("cancel-create-chan")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.close_modal(cx);
                                }),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("submit-create-chan")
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
                                    this.submit_create_channel(cx);
                                }),
                            )
                            .child("Create"),
                    ),
            )
    }

    fn render_new_dm_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);
        let own_pk = self.own_pubkey_hex();
        let quick_people: Vec<(String, String)> = self
            .profiles
            .keys()
            .filter(|pk| own_pk.as_deref() != Some(pk.as_str()))
            .take(8)
            .map(|pk| (pk.clone(), format_pubkey_label(pk, &self.profiles)))
            .collect();

        div()
            .w(px(460.0))
            .bg(theme::color(palette.bg_sidebar))
            .border_1()
            .border_color(theme::color(palette.border_strong))
            .rounded_xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::color(palette.text_primary))
                    .child("New Direct Message"),
            )
            .child(self.new_dm_input.clone())
            .when(!quick_people.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme::color(palette.text_muted))
                                .child("People in this workspace"),
                        )
                        .children(quick_people.into_iter().map(|(pk, label)| {
                            div()
                                .id(SharedString::from(format!("dm-pick-{pk}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::color(palette.bg_surface_hover)))
                                .text_sm()
                                .text_color(theme::color(palette.text_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_dm_with(pk.clone(), cx);
                                    }),
                                )
                                .child(label)
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("cancel-dm")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.close_modal(cx)),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("submit-dm")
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
                                cx.listener(|this, _, _, cx| this.submit_new_dm(cx)),
                            )
                            .child("Open DM"),
                    ),
            )
    }

    fn render_add_workspace_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);

        div()
            .w(px(460.0))
            .bg(theme::color(palette.bg_sidebar))
            .border_1()
            .border_color(theme::color(palette.border_strong))
            .rounded_xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::color(palette.text_primary))
                    .child("Add Workspace"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .child("Workspace Name"),
                    )
                    .child(self.new_workspace_name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .child("Relay URL"),
                    )
                    .child(self.new_workspace_relay.clone()),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("cancel-ws")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.close_modal(cx)),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("submit-ws")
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
                                cx.listener(|this, _, _, cx| this.submit_add_workspace(cx)),
                            )
                            .child("Add & Switch"),
                    ),
            )
    }

    fn render_attach_file_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::current(cx);

        div()
            .w(px(460.0))
            .bg(theme::color(palette.bg_sidebar))
            .border_1()
            .border_color(theme::color(palette.border_strong))
            .rounded_xl()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::color(palette.text_primary))
                    .child("Attach File (Blossom Upload)"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme::color(palette.text_muted))
                    .child("Enter a local file path to upload alongside your next message."),
            )
            .child(self.attach_file_input.clone())
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        div()
                            .id("cancel-attach")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(theme::color(palette.bg_surface))
                            .text_xs()
                            .text_color(theme::color(palette.text_secondary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.close_modal(cx)),
                            )
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("submit-attach")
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
                                cx.listener(|this, _, _, cx| this.submit_attach_file(cx)),
                            )
                            .child("Attach"),
                    ),
            )
    }
}
