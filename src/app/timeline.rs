use super::{
    clamp_index, collapse_thread_replies, short_id, App, ChannelScope, Focus, PendingLinkPreview,
    PendingMediaDownload, ThreadContext, TimelineMode,
};
use crate::client::app_data::thread_context_key;
use crate::client::{Channel, Message, TuiMessageView};

const OLDER_HISTORY_PAGE_SIZE: u32 = 500;

impl App {
    pub(super) fn is_own_pubkey(&self, pubkey: &str) -> bool {
        self.profile
            .as_ref()
            .is_some_and(|profile| profile.pubkey.eq_ignore_ascii_case(pubkey))
            || self
                .cli
                .public_key_hex()
                .is_some_and(|own_pubkey| own_pubkey.eq_ignore_ascii_case(pubkey))
    }

    pub(super) fn signal_followed_thread_reply(&mut self, message: &TuiMessageView) {
        let Some(root_id) = message
            .thread_root_id
            .as_deref()
            .filter(|root_id| !root_id.is_empty())
        else {
            return;
        };
        if self.thread_root.as_deref() == Some(root_id) || !self.is_thread_followed(root_id) {
            return;
        }
        if self.is_own_pubkey(&message.pubkey) {
            return;
        }
        self.attention_notice = Some(format!(
            "New reply in followed thread {}",
            super::short_id(root_id)
        ));
    }

    pub fn is_thread_followed(&self, root_id: &str) -> bool {
        self.workspace_config
            .thread_follows
            .get(self.active_workspace_id())
            .is_some_and(|entries| entries.contains_key(root_id))
    }

    pub fn thread_has_unread(&self, channel_id: &str, root_id: &str) -> bool {
        let Some(last_reply_at) = self
            .thread_summaries
            .get(root_id)
            .and_then(|summary| summary.last_reply_at)
        else {
            return false;
        };
        let frontiers = self
            .workspace_config
            .read_frontiers
            .get(self.active_workspace_id());
        let channel_frontier = frontiers
            .and_then(|contexts| contexts.get(channel_id))
            .copied()
            .unwrap_or_default();
        let thread_frontier = frontiers
            .and_then(|contexts| contexts.get(&thread_context_key(root_id)))
            .copied()
            .unwrap_or_default();
        last_reply_at > channel_frontier.max(thread_frontier)
    }

    pub fn toggle_selected_thread_follow(&mut self) {
        let root_id = self
            .thread_root
            .clone()
            .or_else(|| self.selected_timeline_message().map(|message| message.id));
        let Some(root_id) = root_id.filter(|id| !id.is_empty()) else {
            self.status = "No thread selected".to_string();
            return;
        };
        let workspace_id = self.active_workspace_id().to_string();
        let entries = self
            .workspace_config
            .thread_follows
            .entry(workspace_id)
            .or_default();
        let followed = if entries.remove(&root_id).is_some() {
            false
        } else {
            entries.insert(root_id.clone(), super::now_seconds());
            while entries.len() > 500 {
                let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, followed_at)| **followed_at)
                    .map(|(id, _)| id.clone())
                else {
                    break;
                };
                entries.remove(&oldest);
            }
            true
        };
        self.save_workspace_config("thread follows");
        self.status = format!(
            "{} thread {}",
            if followed { "Following" } else { "Unfollowed" },
            super::short_id(&root_id)
        );
    }

    /// Load one older page for the active channel/thread, preserving the
    /// selected message where possible.
    pub async fn load_older_messages(&mut self) {
        if self.timeline_mode != TimelineMode::Channel {
            self.status = "Older history is only available in the channel timeline".to_string();
            return;
        }
        let Some(channel) = self.active_channel() else {
            self.status = "No channel selected".to_string();
            return;
        };
        let until = older_history_until(&self.messages);
        let selected_id = self
            .selected_timeline_message()
            .map(|message| message.id.clone());
        let result = if let Some(root) = self.thread_root.clone() {
            self.get_thread_messages_before(&channel.id, &root, until, OLDER_HISTORY_PAGE_SIZE)
                .await
        } else if self.window_active {
            // NIP-CW: page with the relay-provided composite cursor; the
            // kind-39006 bounds are the only authority on exhaustion.
            let Some(cursor) = self.window_next_cursor.clone() else {
                self.status = "No older messages".to_string();
                return;
            };
            self.load_channel_window_older(&channel.id, &cursor).await
        } else {
            self.get_channel_messages_before(&channel.id, until, OLDER_HISTORY_PAGE_SIZE)
                .await
        };
        match result {
            Ok(mut page) => {
                if self.thread_root.is_none() && !channel.channel_type.eq_ignore_ascii_case("forum")
                {
                    for (root_id, incoming) in collapse_thread_replies(&mut page) {
                        let summary = self.thread_summaries.entry(root_id).or_default();
                        summary.reply_count =
                            summary.reply_count.saturating_add(incoming.reply_count);
                        summary.descendant_count = summary
                            .descendant_count
                            .saturating_add(incoming.descendant_count);
                        summary.last_reply_at = summary.last_reply_at.max(incoming.last_reply_at);
                    }
                }
                self.remember_message_author_profiles(&page).await;
                let (messages, added) = merge_history_page(self.messages.clone(), page);
                self.messages = messages;
                if let Some(id) = selected_id {
                    if let Some(position) = self.messages.iter().position(|m| m.id == id) {
                        self.selected_message = position;
                    } else {
                        self.selected_message = self
                            .selected_message
                            .saturating_add(added)
                            .min(self.messages.len().saturating_sub(1));
                    }
                }
                self.reset_message_detail_scroll();
                if added == 0 {
                    self.status = "No older messages".to_string();
                } else {
                    self.status = format!("Loaded {added} older ({} total)", self.messages.len());
                }
            }
            Err(error) => self.status = format!("older: {error}"),
        }
    }

    pub async fn delete_selected_message(&mut self) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        if message.id.is_empty() {
            self.status = "Selected message has no event id".to_string();
            return;
        }

        match self.delete_message(&message.id).await {
            Ok(_) => {
                let deleted = short_id(&message.id).to_string();
                self.remove_selected_timeline_message();
                self.selected_reactions.clear();
                self.status = format!("Deleted {deleted}");
            }
            Err(error) => self.status = format!("delete: {error}"),
        }
    }

    pub async fn vote_on_selected_message(&mut self, direction: &'static str) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        if message.id.is_empty() {
            self.status = "Selected message has no event id".to_string();
            return;
        }

        match self.vote_message_native(&message.id, direction).await {
            Ok(_) => {
                self.status = format!(
                    "{}voted {}",
                    if direction == "up" { "Up" } else { "Down" },
                    short_id(&message.id)
                );
            }
            Err(error) => self.status = format!("vote: {error}"),
        }
    }

    pub async fn add_reaction_to_selected_message(&mut self) {
        self.react_to_selected_message(true).await;
    }

    pub async fn remove_reaction_from_selected_message(&mut self) {
        self.react_to_selected_message(false).await;
    }

    pub(super) async fn load_selected_channel(&mut self) {
        let Some(channel) = self.channels.get(self.selected_channel).cloned() else {
            return;
        };
        self.begin_unread_session(&channel.id, None);
        self.active_channel_id = Some(channel.id.clone());
        self.thread_root = None;
        self.thread_context = None;
        self.timeline_mode = TimelineMode::Channel;
        self.edit_target = None;
        self.pulse_reply_target = None;
        self.selected_reactions.clear();
        self.selected_channel_detail = Some(channel.clone());
        self.channel_members.clear();
        self.loading_channel_id = Some(channel.id.clone());
        self.pending_active_refresh = true;

        // Paint the last-known timeline immediately. The event loop consumes
        // `pending_active_refresh` after this handler returns, so no relay work
        // delays the next terminal draw.
        if let Some(snapshot) = self.channel_snapshot_cache.get(&channel.id).cloned() {
            self.messages = snapshot.messages;
            self.thread_summaries = snapshot.summaries;
            self.window_active = snapshot.window_active;
            self.window_has_more = snapshot.window_has_more;
            self.window_next_cursor = snapshot.window_next_cursor;
            self.remember_latest_message_for(&channel.id);
            let latest = self.latest_active_message_at();
            self.mark_channel_read_at(&channel.id, latest);
            self.selected_message = self.messages.len().saturating_sub(1);
            self.reset_message_detail_scroll();
            self.restore_active_channel_draft();
            self.status = format!("Opened #{}; refreshing…", channel.name);
            return;
        }

        self.messages.clear();
        self.thread_summaries.clear();
        self.window_active = false;
        self.window_has_more = false;
        self.window_next_cursor = None;
        self.selected_message = 0;
        self.reset_message_detail_scroll();
        self.restore_active_channel_draft();
        self.status = format!("Opening #{}…", channel.name);
    }

    pub(super) async fn open_selected_channel_search_result(&mut self) {
        let Some(channel) = self
            .channel_search_results
            .get(self.selected_channel_search)
            .cloned()
        else {
            self.status = "No channel search result selected".to_string();
            return;
        };
        self.open_context_channel(channel).await;
    }

    pub(super) async fn open_context_channel(&mut self, channel: Channel) {
        self.begin_unread_session(&channel.id, None);
        self.thread_root = None;
        self.thread_context = Some(ThreadContext {
            channel_id: channel.id.clone(),
            channel_name: channel.name.clone(),
            return_mode: TimelineMode::Channel,
        });
        self.timeline_mode = TimelineMode::Channel;
        self.edit_target = None;
        self.pulse_reply_target = None;
        self.selected_channel_detail = Some(channel.clone());
        match self.load_channel_window_head(&channel.id).await {
            Ok(messages) => {
                self.remember_message_author_profiles(&messages).await;
                self.messages = messages;
                self.selected_message = self.messages.len().saturating_sub(1);
                self.reset_message_detail_scroll();
                self.focus = Focus::Timeline;
                self.refresh_channel_details_for(&channel).await;
                self.refresh_selected_message_reactions().await;
                self.status = format!("Opened #{}", channel.name);
            }
            Err(error) => {
                self.messages.clear();
                self.selected_reactions.clear();
                self.focus = Focus::ChannelSearch;
                self.status = format!("messages: {error}");
            }
        }
    }

    pub(super) async fn open_dm_pubkey(&mut self, pubkey: &str) {
        match self.open_dm_native(pubkey).await {
            Ok(value) => {
                let dm_id = value
                    .get("dm_id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                self.channel_scope = ChannelScope::Conversations;
                self.thread_root = None;
                self.thread_context = None;
                self.timeline_mode = TimelineMode::Channel;
                self.edit_target = None;
                self.focus = Focus::Sidebar;
                self.refresh().await;
                if let Some(dm_id) = dm_id {
                    if let Some(index) =
                        self.channels.iter().position(|channel| channel.id == dm_id)
                    {
                        self.selected_channel = index;
                        self.load_selected_channel().await;
                    }
                }
                self.status = format!("Opened DM with {}", short_id(pubkey));
            }
            Err(error) => self.status = format!("dm: {error}"),
        }
    }

    pub(super) async fn open_selected_thread(&mut self) {
        if self.timeline_mode == TimelineMode::Search {
            self.open_selected_search_thread().await;
            return;
        }
        if self.timeline_mode == TimelineMode::Feed {
            self.open_selected_feed_thread().await;
            return;
        }
        if let Some(thread_root) = self.thread_root.as_deref() {
            self.status = format!("Showing thread {}", short_id(thread_root));
            return;
        }
        let Some(channel) = self.active_channel() else {
            return;
        };
        let Some(message) = self.messages.get(self.selected_message).cloned() else {
            return;
        };
        if message.id.is_empty() {
            return;
        }
        let thread_root = thread_root_for_message(&message);
        match self.get_thread_messages(&channel.id, thread_root).await {
            Ok(messages) => {
                self.begin_unread_session(&channel.id, Some(thread_root));
                self.remember_message_author_profiles(&messages).await;
                self.thread_root = Some(thread_root.to_string());
                self.thread_context = None;
                self.edit_target = None;
                self.messages = messages;
                self.selected_message = self.messages.len().saturating_sub(1);
                self.reset_message_detail_scroll();
                self.refresh_selected_message_reactions().await;
                self.mark_visible_thread_messages_read().await;
                self.status = format!("Opened thread {}", short_id(thread_root));
            }
            Err(error) => {
                self.status = format!("thread: {error}");
            }
        }
    }

    pub(super) async fn open_selected_feed_thread(&mut self) {
        let Some(message) = self.feed.get(self.selected_feed).cloned() else {
            return;
        };
        if message.id.is_empty() {
            return;
        }
        if message.channel_id.is_empty() {
            self.status = "Feed item has no channel id".to_string();
            return;
        }

        match self
            .get_thread_messages(&message.channel_id, &message.id)
            .await
        {
            Ok(messages) => {
                let channel_name = self
                    .channels
                    .iter()
                    .find(|channel| channel.id == message.channel_id)
                    .map(|channel| channel.name.clone())
                    .unwrap_or_else(|| short_id(&message.channel_id).to_string());
                self.remember_message_author_profiles(&messages).await;
                self.begin_unread_session(&message.channel_id, Some(&message.id));
                self.thread_root = Some(message.id.clone());
                self.thread_context = Some(ThreadContext {
                    channel_id: message.channel_id,
                    channel_name,
                    return_mode: TimelineMode::Feed,
                });
                self.edit_target = None;
                self.messages = messages;
                self.selected_message = self.messages.len().saturating_sub(1);
                self.reset_message_detail_scroll();
                self.timeline_mode = TimelineMode::Channel;
                self.focus = Focus::Timeline;
                self.refresh_selected_message_reactions().await;
                self.mark_visible_thread_messages_read().await;
                self.status = format!("Opened feed item {}", short_id(&message.id));
            }
            Err(error) => {
                self.status = format!("thread: {error}");
            }
        }
    }

    pub(super) async fn open_selected_search_thread(&mut self) {
        let Some(message) = self
            .search_results
            .get(self.selected_search_result)
            .cloned()
        else {
            return;
        };
        if message.id.is_empty() {
            return;
        }
        if message.channel_id.is_empty() {
            self.status = "Search result has no channel id".to_string();
            return;
        }

        match self
            .get_thread_messages(&message.channel_id, &message.id)
            .await
        {
            Ok(messages) => {
                let channel_name = self
                    .channels
                    .iter()
                    .find(|channel| channel.id == message.channel_id)
                    .map(|channel| channel.name.clone())
                    .unwrap_or_else(|| short_id(&message.channel_id).to_string());
                self.remember_message_author_profiles(&messages).await;
                self.begin_unread_session(&message.channel_id, Some(&message.id));
                self.thread_root = Some(message.id.clone());
                self.thread_context = Some(ThreadContext {
                    channel_id: message.channel_id,
                    channel_name,
                    return_mode: TimelineMode::Search,
                });
                self.edit_target = None;
                self.messages = messages;
                self.selected_message = self.messages.len().saturating_sub(1);
                self.reset_message_detail_scroll();
                self.timeline_mode = TimelineMode::Channel;
                self.refresh_selected_message_reactions().await;
                self.mark_visible_thread_messages_read().await;
                self.status = format!("Opened search result {}", short_id(&message.id));
            }
            Err(error) => {
                self.status = format!("thread: {error}");
            }
        }
    }

    async fn react_to_selected_message(&mut self, add: bool) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        if message.id.is_empty() {
            self.status = "Selected message has no event id".to_string();
            return;
        }

        let emoji = "+";
        let result = if add {
            self.add_reaction_to_event(&message.id, emoji, None).await
        } else {
            self.remove_reaction_from_event(&message.id, emoji).await
        };
        match result {
            Ok(_) => {
                let action = if add { "Reacted" } else { "Removed reaction" };
                self.refresh_selected_message_reactions().await;
                self.status = format!("{action} {emoji} on {}", short_id(&message.id));
            }
            Err(error) => {
                let action = if add { "react" } else { "remove reaction" };
                self.status = format!("{action}: {error}");
            }
        }
    }

    pub fn selected_timeline_message(&self) -> Option<Message> {
        match self.timeline_mode {
            TimelineMode::Channel => self.messages.get(self.selected_message).cloned(),
            TimelineMode::Search => self
                .search_results
                .get(self.selected_search_result)
                .cloned(),
            TimelineMode::Feed => self.feed.get(self.selected_feed).cloned(),
            TimelineMode::Pulse => self.pulse.get(self.selected_pulse).cloned(),
        }
    }

    pub fn copy_selected_message_to_clipboard(&mut self) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        if message.content.is_empty() {
            self.status = "Selected message is empty".to_string();
            return;
        }
        match crate::clipboard::copy_text(&message.content) {
            Ok(()) => {
                self.status = format!("Copied message {} to clipboard", short_id(&message.id));
            }
            Err(error) => {
                self.status = format!("copy message: {error}");
            }
        }
    }

    /// Queue a download of the selected message's media attachments. The
    /// main loop picks this up and runs it off the render loop.
    pub fn queue_selected_message_media_download(&mut self) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        let urls = crate::render::message_media_urls(&message.content);
        if urls.is_empty() {
            self.status = "Selected message has no media".to_string();
            return;
        }
        self.pending_media_download = Some(PendingMediaDownload {
            message_id: message.id.clone(),
            urls,
        });
        self.status = "Downloading message media…".to_string();
    }

    pub fn take_pending_media_download(&mut self) -> Option<PendingMediaDownload> {
        self.pending_media_download.take()
    }

    /// Queue link-preview fetches for the selected message's HTTPS links.
    /// The main loop picks this up and runs it off the render loop.
    pub fn queue_selected_message_link_previews(&mut self) {
        let Some(message) = self.selected_timeline_message() else {
            self.status = "No message selected".to_string();
            return;
        };
        let urls = crate::render::message_link_urls(&message.content);
        if urls.is_empty() {
            self.status = "Selected message has no HTTPS links".to_string();
            return;
        }
        self.pending_link_preview = Some(PendingLinkPreview {
            message_id: message.id.clone(),
            urls,
        });
        self.status = "Fetching link previews…".to_string();
    }

    pub fn take_pending_link_preview(&mut self) -> Option<PendingLinkPreview> {
        self.pending_link_preview.take()
    }

    /// Store fetched previews; a re-fetch replaces earlier results.
    pub fn apply_link_previews(
        &mut self,
        message_id: String,
        previews: Vec<crate::link_preview::LinkPreview>,
    ) {
        if previews.is_empty() {
            self.link_previews.remove(&message_id);
        } else {
            self.link_previews.insert(message_id, previews);
        }
    }

    pub fn reset_message_detail_scroll(&mut self) {
        self.message_detail_scroll = 0;
    }

    pub fn scroll_message_detail_down(&mut self) {
        if self.selected_timeline_message().is_none() {
            self.status = "No message selected".to_string();
            return;
        }
        let opened = !self.detail_panel_visible;
        if opened {
            self.set_detail_panel_visible(true);
        }
        self.message_detail_scroll = self.message_detail_scroll.saturating_add(8);
        self.status = if opened {
            "Opened and scrolled message detail".to_string()
        } else {
            "Scrolled message detail".to_string()
        };
    }

    pub fn scroll_message_detail_up(&mut self) {
        if self.selected_timeline_message().is_none() {
            self.status = "No message selected".to_string();
            return;
        }
        self.message_detail_scroll = self.message_detail_scroll.saturating_sub(8);
        self.status = if self.message_detail_scroll == 0 {
            "Message detail at top".to_string()
        } else {
            "Scrolled message detail".to_string()
        };
    }

    pub fn scroll_message_detail_top(&mut self) {
        self.reset_message_detail_scroll();
        self.status = "Message detail at top".to_string();
    }

    pub fn scroll_message_detail_bottom(&mut self) {
        if self.selected_timeline_message().is_none() {
            self.status = "No message selected".to_string();
            return;
        }
        let opened = !self.detail_panel_visible;
        if opened {
            self.set_detail_panel_visible(true);
        }
        self.message_detail_scroll = u16::MAX;
        self.status = if opened {
            "Opened message detail at bottom".to_string()
        } else {
            "Message detail at bottom".to_string()
        };
    }

    pub async fn refresh_selected_message_reactions(&mut self) {
        let Some(message) = self.selected_timeline_message() else {
            self.selected_reactions.clear();
            return;
        };
        if message.id.is_empty() {
            self.selected_reactions.clear();
            return;
        }

        match self.get_message_reactions(&message.id).await {
            Ok(reactions) => {
                self.selected_reactions = reactions;
                let actors = self.unknown_reaction_actor_pubkeys();
                self.remember_profiles_for_pubkeys(actors).await;
            }
            Err(error) => {
                self.selected_reactions.clear();
                self.status = format!("reactions: {error}");
            }
        }
    }

    fn remove_selected_timeline_message(&mut self) {
        match self.timeline_mode {
            TimelineMode::Channel => {
                if self.selected_message < self.messages.len() {
                    self.messages.remove(self.selected_message);
                    clamp_index(&mut self.selected_message, self.messages.len());
                }
            }
            TimelineMode::Search => {
                if self.selected_search_result < self.search_results.len() {
                    self.search_results.remove(self.selected_search_result);
                    clamp_index(&mut self.selected_search_result, self.search_results.len());
                }
            }
            TimelineMode::Feed => {
                if self.selected_feed < self.feed.len() {
                    self.feed.remove(self.selected_feed);
                    clamp_index(&mut self.selected_feed, self.feed.len());
                }
            }
            TimelineMode::Pulse => {
                if self.selected_pulse < self.pulse.len() {
                    self.pulse.remove(self.selected_pulse);
                    clamp_index(&mut self.selected_pulse, self.pulse.len());
                }
            }
        }
    }

    pub(super) fn update_selected_timeline_message_content(
        &mut self,
        event_id: &str,
        content: &str,
    ) {
        for message in self
            .messages
            .iter_mut()
            .chain(self.search_results.iter_mut())
            .chain(self.feed.iter_mut())
            .chain(self.pulse.iter_mut())
            .filter(|message| message.id == event_id)
        {
            message.content = content.to_string();
        }
    }
}

pub(super) fn older_history_until(messages: &[Message]) -> Option<u64> {
    messages
        .iter()
        .filter(|message| message.created_at > 0)
        .map(|message| message.created_at)
        .min()
        .map(|created_at| created_at.saturating_sub(1))
}

pub(super) fn merge_history_page(
    existing: Vec<Message>,
    page: Vec<Message>,
) -> (Vec<Message>, usize) {
    let before = existing.len();
    let mut by_id = std::collections::BTreeMap::new();
    let mut idless = Vec::new();
    for message in page.into_iter().chain(existing) {
        if message.id.is_empty() {
            idless.push(message);
        } else {
            by_id.entry(message.id.clone()).or_insert(message);
        }
    }
    let mut merged = by_id.into_values().chain(idless).collect::<Vec<_>>();
    merged.sort_by_key(|message| (message.created_at, message.id.clone()));
    let added = merged.len().saturating_sub(before);
    (merged, added)
}

pub(super) fn thread_root_for_message(message: &Message) -> &str {
    message
        .thread_root_id
        .as_deref()
        .filter(|root| !root.is_empty())
        .unwrap_or(&message.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, created_at: u64) -> Message {
        Message {
            id: id.to_string(),
            created_at,
            ..Message::default()
        }
    }

    #[test]
    fn older_history_until_uses_before_oldest_loaded_message() {
        assert_eq!(
            older_history_until(&[message("newer", 20), message("older", 10)]),
            Some(9)
        );
    }

    #[test]
    fn merge_history_page_orders_and_dedupes_by_event_id() {
        let existing = vec![message("b", 20), message("c", 30)];
        let page = vec![message("a", 10), message("b", 20)];

        let (merged, added) = merge_history_page(existing, page);

        assert_eq!(added, 1);
        assert_eq!(
            merged
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
    }
}
