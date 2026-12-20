use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use buzz_app_core::cli::BuzzCli;
use buzz_app_core::client::{
    timeline_profile_pubkeys, Channel, ChannelMember, ChannelPreferenceKind, ChannelSections,
    ConversationKind, CreateChannelOptions, Message, PresenceStatus, Reaction, RelayAgentInfo,
    ThreadSummary, UserProfile, WindowCursor,
};
use buzz_app_core::identity::IdentityStore;
use buzz_app_core::live::{LiveChannelTarget, LiveEvent, LiveWorkspaceTarget};
use buzz_app_core::local_relay::{LocalRefreshScope, LocalRelayEvent, SyncStatus};
use buzz_app_core::refresh::{
    AgentRefreshEvent, AgentRefreshTarget, ChannelScope, HydrateTarget, ReadStateSyncTarget,
    RefreshEvent, RefreshKind, RefreshTarget, TimelineMode,
};
use buzz_app_core::workspace::{TuiWorkspace, WorkspaceConfig};
use gpui::{
    actions, div, prelude::*, App, Context, Entity, FocusHandle, Focusable, KeyBinding,
    Subscription, Window,
};
use nostr::Keys;

use crate::onboarding::{OnboardingCompleted, OnboardingView};
use crate::runtime::{DesktopRuntime, RuntimeCommand, RuntimeEvent, WorkspaceCredentials};
use crate::state::{
    active_mention_query, apply_mention_completion, channel_display_name, format_pubkey_label,
    merge_messages_sorted,
};
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme;

actions!(
    buzz_desktop,
    [
        OpenQuickSwitcher,
        RefreshNow,
        CloseOverlay,
        ToggleAgentsPanel,
        ToggleSearchPanel,
        QuitApp,
    ]
);

pub fn bind_desktop_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-k", OpenQuickSwitcher, None),
        KeyBinding::new("cmd-k", OpenQuickSwitcher, None),
        KeyBinding::new("ctrl-r", RefreshNow, None),
        KeyBinding::new("cmd-r", RefreshNow, None),
        KeyBinding::new("escape", CloseOverlay, None),
        KeyBinding::new("ctrl-q", QuitApp, None),
        KeyBinding::new("cmd-q", QuitApp, None),
    ]);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RightPanel {
    None,
    Thread,
    Agents,
    Search,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveModal {
    None,
    QuickSwitcher,
    CreateChannel,
    NewDm,
    AddWorkspace,
    AttachFile,
}

#[derive(Clone, Debug)]
pub struct DesktopBootstrap {
    pub default_relay: String,
    pub private_key: Option<String>,
    pub auth_tag: Option<String>,
    pub refresh_interval: u64,
    pub identity_store: IdentityStore,
    pub workspace_store_path: PathBuf,
    pub workspace_config: WorkspaceConfig,
}

pub struct BuzzDesktop {
    pub focus_handle: FocusHandle,
    pub runtime: DesktopRuntime,
    pub cli: BuzzCli,
    pub workspace_store_path: PathBuf,
    pub workspace_config: WorkspaceConfig,
    pub onboarding: Option<Entity<OnboardingView>>,

    // Sidebar & channel state
    pub channel_scope: ChannelScope,
    pub channels: Vec<Channel>,
    pub active_channel_id: Option<String>,
    pub active_channel_detail: Option<Channel>,
    pub active_channel_members: Vec<ChannelMember>,
    pub starred_channel_ids: BTreeSet<String>,
    pub muted_channel_ids: BTreeSet<String>,
    pub channel_sections: ChannelSections,
    pub unread_counts: BTreeMap<String, u64>,
    pub sidebar_filter: Entity<TextInput>,

    // Timeline & thread state
    pub messages: Vec<Message>,
    pub thread_summaries: BTreeMap<String, ThreadSummary>,
    pub reactions_by_event: BTreeMap<String, Vec<Reaction>>,
    pub window_has_more: bool,
    pub window_next_cursor: Option<WindowCursor>,
    pub loading_older: bool,
    pub typing_users: BTreeMap<String, Instant>,
    pub composer: Entity<TextInput>,
    pub editing_message_id: Option<String>,
    pub pending_mention_pubkeys: BTreeMap<String, String>,
    pub pending_attachments: Vec<String>,

    // Right panel state
    pub right_panel: RightPanel,
    pub active_thread_root_id: Option<String>,
    pub thread_messages: Vec<Message>,
    pub thread_loading: bool,
    pub thread_composer: Entity<TextInput>,
    pub agents: Vec<RelayAgentInfo>,
    pub agents_loading: bool,
    pub search_input: Entity<TextInput>,
    pub search_results: Vec<Message>,
    pub search_loading: bool,

    // Modals & form inputs
    pub modal: ActiveModal,
    pub quick_switcher_input: Entity<TextInput>,
    pub create_channel_name: Entity<TextInput>,
    pub create_channel_desc: Entity<TextInput>,
    pub create_channel_is_private: bool,
    pub create_channel_is_forum: bool,
    pub new_dm_input: Entity<TextInput>,
    pub new_workspace_name: Entity<TextInput>,
    pub new_workspace_relay: Entity<TextInput>,
    pub attach_file_input: Entity<TextInput>,

    // Shared caches & status
    pub profiles: BTreeMap<String, UserProfile>,
    pub sync_status: Option<SyncStatus>,
    pub presence: PresenceStatus,
    pub banner_notice: Option<String>,
    pub banner_error: Option<String>,
    pub pending_select_channel_id: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for BuzzDesktop {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BuzzDesktop {
    pub fn new(bootstrap: DesktopBootstrap, cx: &mut Context<Self>) -> anyhow::Result<Self> {
        let runtime = DesktopRuntime::start(bootstrap.refresh_interval)?;

        let active_ws = bootstrap
            .workspace_config
            .workspaces
            .get(bootstrap.workspace_config.active_index())
            .cloned()
            .unwrap_or_else(|| TuiWorkspace {
                id: "default".to_string(),
                name: "default".to_string(),
                relay: bootstrap.default_relay.clone(),
                repos_dir: None,
                auth_tag: None,
            });

        let auth_tag = active_ws.auth_tag.clone().or(bootstrap.auth_tag.clone());
        let cli = BuzzCli::new(
            active_ws.relay.clone(),
            bootstrap.private_key.clone(),
            auth_tag,
        );

        let sidebar_filter = cx.new(|cx| TextInput::new("Filter channels…", cx));
        let composer = cx.new(|cx| TextInput::new("Message channel…", cx).multiline(true));
        let thread_composer = cx.new(|cx| TextInput::new("Reply in thread…", cx).multiline(true));
        let search_input = cx.new(|cx| TextInput::new("Search relay messages…", cx));
        let quick_switcher_input =
            cx.new(|cx| TextInput::new("Jump to channel, DM, or workspace…", cx));
        let create_channel_name = cx.new(|cx| TextInput::new("e.g. engineering", cx));
        let create_channel_desc = cx.new(|cx| TextInput::new("Optional topic or description", cx));
        let new_dm_input = cx.new(|cx| TextInput::new("npub1... or hex pubkey", cx));
        let new_workspace_name = cx.new(|cx| TextInput::new("e.g. team-buzz", cx));
        let new_workspace_relay = cx.new(|cx| TextInput::new("https://buzz.example.com", cx));
        let attach_file_input =
            cx.new(|cx| TextInput::new("/path/to/file.png (uploaded via Blossom)", cx));

        let mut subscriptions = Vec::new();

        subscriptions.push(
            cx.subscribe(&sidebar_filter, |this, _, event, cx| match event {
                TextInputEvent::Changed(_) => cx.notify(),
                TextInputEvent::Escape => {
                    this.sidebar_filter.update(cx, |input, cx| input.clear(cx));
                    cx.notify();
                }
                TextInputEvent::Submit(_) => {}
            }),
        );

        subscriptions.push(cx.subscribe(&composer, |this, _, event, cx| match event {
            TextInputEvent::Submit(content) => {
                this.send_channel_message(content.clone(), cx);
            }
            TextInputEvent::Changed(content) => {
                if this.editing_message_id.is_none() {
                    this.save_active_draft(content);
                }
                if !content.trim().is_empty() {
                    this.notify_typing(None);
                }
                cx.notify();
            }
            TextInputEvent::Escape => {
                if this.editing_message_id.is_some() {
                    this.cancel_edit(cx);
                }
            }
        }));

        subscriptions.push(
            cx.subscribe(&thread_composer, |this, _, event, cx| match event {
                TextInputEvent::Submit(content) => {
                    this.send_thread_reply(content.clone(), cx);
                }
                TextInputEvent::Changed(content) => {
                    if !content.trim().is_empty() {
                        let root = this.active_thread_root_id.clone();
                        this.notify_typing(root);
                    }
                }
                TextInputEvent::Escape => {
                    this.right_panel = RightPanel::None;
                    cx.notify();
                }
            }),
        );

        subscriptions.push(
            cx.subscribe(&search_input, |this, _, event, cx| match event {
                TextInputEvent::Submit(query) => {
                    this.run_search(query.clone(), cx);
                }
                TextInputEvent::Escape => {
                    this.right_panel = RightPanel::None;
                    cx.notify();
                }
                TextInputEvent::Changed(_) => {}
            }),
        );

        subscriptions.push(
            cx.subscribe(&quick_switcher_input, |this, _, event, cx| match event {
                TextInputEvent::Changed(_) => cx.notify(),
                TextInputEvent::Submit(_) => {
                    this.select_first_quick_switcher_match(cx);
                }
                TextInputEvent::Escape => {
                    this.close_modal(cx);
                }
            }),
        );

        subscriptions.push(
            cx.subscribe(&create_channel_name, |this, _, event, cx| match event {
                TextInputEvent::Submit(_) => this.submit_create_channel(cx),
                TextInputEvent::Escape => this.close_modal(cx),
                TextInputEvent::Changed(_) => {}
            }),
        );

        subscriptions.push(
            cx.subscribe(&create_channel_desc, |this, _, event, cx| match event {
                TextInputEvent::Submit(_) => this.submit_create_channel(cx),
                TextInputEvent::Escape => this.close_modal(cx),
                TextInputEvent::Changed(_) => {}
            }),
        );

        subscriptions.push(
            cx.subscribe(&new_dm_input, |this, _, event, cx| match event {
                TextInputEvent::Submit(_) => this.submit_new_dm(cx),
                TextInputEvent::Escape => this.close_modal(cx),
                TextInputEvent::Changed(_) => {}
            }),
        );

        subscriptions.push(
            cx.subscribe(&new_workspace_relay, |this, _, event, cx| match event {
                TextInputEvent::Submit(_) => this.submit_add_workspace(cx),
                TextInputEvent::Escape => this.close_modal(cx),
                TextInputEvent::Changed(_) => {}
            }),
        );

        subscriptions.push(
            cx.subscribe(&attach_file_input, |this, _, event, cx| match event {
                TextInputEvent::Submit(_) => this.submit_attach_file(cx),
                TextInputEvent::Escape => this.close_modal(cx),
                TextInputEvent::Changed(_) => {}
            }),
        );

        let onboarding = if bootstrap.private_key.is_none() {
            let view = cx.new(|cx| {
                OnboardingView::new(
                    active_ws.relay.clone(),
                    bootstrap.identity_store.clone(),
                    bootstrap.workspace_store_path.clone(),
                    bootstrap.workspace_config.clone(),
                    cx,
                )
            });
            subscriptions.push(cx.subscribe(
                &view,
                |this, _, completed: &OnboardingCompleted, cx| {
                    this.complete_onboarding(completed.clone(), cx);
                },
            ));
            Some(view)
        } else {
            None
        };

        let event_rx = runtime.events();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = event_rx.recv().await {
                if this
                    .update(cx, |desktop, cx| {
                        desktop.handle_runtime_event(event, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let mut desktop = Self {
            focus_handle: cx.focus_handle(),
            runtime,
            cli,
            workspace_store_path: bootstrap.workspace_store_path,
            workspace_config: bootstrap.workspace_config,
            onboarding,
            channel_scope: ChannelScope::Conversations,
            channels: Vec::new(),
            active_channel_id: None,
            active_channel_detail: None,
            active_channel_members: Vec::new(),
            starred_channel_ids: BTreeSet::new(),
            muted_channel_ids: BTreeSet::new(),
            channel_sections: ChannelSections::default(),
            unread_counts: BTreeMap::new(),
            sidebar_filter,
            messages: Vec::new(),
            thread_summaries: BTreeMap::new(),
            reactions_by_event: BTreeMap::new(),
            window_has_more: false,
            window_next_cursor: None,
            loading_older: false,
            typing_users: BTreeMap::new(),
            composer,
            editing_message_id: None,
            pending_mention_pubkeys: BTreeMap::new(),
            pending_attachments: Vec::new(),
            right_panel: RightPanel::None,
            active_thread_root_id: None,
            thread_messages: Vec::new(),
            thread_loading: false,
            thread_composer,
            agents: Vec::new(),
            agents_loading: false,
            search_input,
            search_results: Vec::new(),
            search_loading: false,
            modal: ActiveModal::None,
            quick_switcher_input,
            create_channel_name,
            create_channel_desc,
            create_channel_is_private: false,
            create_channel_is_forum: false,
            new_dm_input,
            new_workspace_name,
            new_workspace_relay,
            attach_file_input,
            profiles: BTreeMap::new(),
            sync_status: None,
            presence: PresenceStatus::Online,
            banner_notice: None,
            banner_error: None,
            pending_select_channel_id: None,
            _subscriptions: subscriptions,
        };

        if desktop.onboarding.is_none() {
            desktop.activate_current_workspace(cx);
        }

        Ok(desktop)
    }

    pub fn active_workspace(&self) -> Option<&TuiWorkspace> {
        self.workspace_config
            .workspaces
            .get(self.workspace_config.active_index())
    }

    pub fn active_workspace_id(&self) -> &str {
        self.active_workspace()
            .map(|ws| ws.id.as_str())
            .unwrap_or("default")
    }

    pub fn own_pubkey_hex(&self) -> Option<String> {
        self.cli.public_key_hex()
    }

    pub fn active_channel(&self) -> Option<&Channel> {
        let id = self.active_channel_id.as_deref()?;
        self.channels
            .iter()
            .find(|c| c.id == id)
            .or(self.active_channel_detail.as_ref())
    }

    pub fn credentials(&self) -> Option<WorkspaceCredentials> {
        Some(WorkspaceCredentials {
            relay_url: self.cli.relay_url().to_string(),
            private_key: self.cli.private_key()?,
            auth_tag: self.cli.auth_tag(),
        })
    }

    fn complete_onboarding(&mut self, completed: OnboardingCompleted, cx: &mut Context<Self>) {
        self.workspace_config =
            WorkspaceConfig::load_or_default(&self.workspace_store_path, &completed.relay_url)
                .unwrap_or_else(|_| WorkspaceConfig::with_default(&completed.relay_url));
        let auth_tag = self
            .active_workspace()
            .and_then(|ws| ws.auth_tag.clone())
            .or_else(|| self.cli.auth_tag());
        self.cli = BuzzCli::new(completed.relay_url, Some(completed.private_key), auth_tag);
        self.onboarding = None;
        self.banner_notice = completed.warning;
        self.activate_current_workspace(cx);
        cx.notify();
    }

    pub fn activate_current_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        self.channels.clear();
        self.active_channel_id = None;
        self.active_channel_detail = None;
        self.active_channel_members.clear();
        self.messages.clear();
        self.thread_summaries.clear();
        self.reactions_by_event.clear();
        self.typing_users.clear();
        self.thread_messages.clear();
        self.active_thread_root_id = None;
        self.agents.clear();
        self.search_results.clear();
        self.window_has_more = false;
        self.window_next_cursor = None;
        self.sync_status = Some(SyncStatus::Cached);
        self.banner_error = None;

        self.runtime
            .send(RuntimeCommand::ActivateWorkspace { creds });
        cx.notify();
    }

    pub fn switch_workspace(&mut self, workspace_id: String, cx: &mut Context<Self>) {
        if self.active_workspace_id() == workspace_id {
            return;
        }
        let Some(target) = self
            .workspace_config
            .workspaces
            .iter()
            .find(|ws| ws.id == workspace_id)
            .cloned()
        else {
            return;
        };
        self.workspace_config.active_id = target.id.clone();
        let _ = self.workspace_config.save(&self.workspace_store_path);
        self.cli = BuzzCli::new(
            target.relay,
            self.cli.private_key(),
            target.auth_tag.or_else(|| self.cli.auth_tag()),
        );
        self.activate_current_workspace(cx);
    }

    pub fn request_refresh(&self, kind: RefreshKind) {
        let Some(private_key) = self.cli.private_key() else {
            return;
        };
        let selected_idx = self
            .active_channel_id
            .as_deref()
            .and_then(|id| self.channels.iter().position(|c| c.id == id))
            .unwrap_or(0);
        let active_type = self.active_channel().map(|c| c.channel_type.clone());
        let read_frontiers = self
            .workspace_config
            .read_frontiers
            .get(self.active_workspace_id())
            .cloned()
            .unwrap_or_default();
        let target = RefreshTarget {
            relay_url: self.cli.relay_url().to_string(),
            private_key: Some(private_key),
            auth_tag: self.cli.auth_tag(),
            channel_scope: self.channel_scope,
            selected_channel: selected_idx,
            active_channel_id: self.active_channel_id.clone(),
            active_channel_type: active_type,
            thread_root: None,
            timeline_mode: TimelineMode::Channel,
            timeline_focused: true,
            feed_type: None,
            selected_message_id: None,
            known_author_pubkeys: self.profiles.keys().cloned().collect(),
            read_frontiers,
            channel_ids: self.channels.iter().map(|c| c.id.clone()).collect(),
        };
        self.runtime
            .send(RuntimeCommand::RequestRefresh { kind, target });
    }

    pub fn sync_live_subscriptions(&self) {
        let relay_url = self.cli.relay_url().to_string();
        let presence_pubkeys: Vec<String> = self
            .active_channel_members
            .iter()
            .map(|m| m.pubkey.clone())
            .take(100)
            .collect();
        let channel = self
            .active_channel_id
            .as_ref()
            .map(|channel_id| LiveChannelTarget {
                relay_url: relay_url.clone(),
                channel_id: channel_id.clone(),
                presence_pubkeys: presence_pubkeys.clone(),
                since: self.messages.last().map(|m| m.created_at),
            });
        let workspace = Some(LiveWorkspaceTarget {
            relay_url,
            presence_pubkeys,
            since: None,
        });
        self.runtime
            .send(RuntimeCommand::SyncLive { channel, workspace });
    }

    pub fn select_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
            return;
        }
        self.active_channel_id = Some(channel_id.clone());
        self.messages.clear();
        self.thread_summaries.clear();
        self.typing_users.clear();
        self.window_has_more = false;
        self.window_next_cursor = None;
        self.loading_older = false;
        if self.right_panel == RightPanel::Thread {
            self.right_panel = RightPanel::None;
            self.active_thread_root_id = None;
            self.thread_messages.clear();
        }
        self.editing_message_id = None;
        self.pending_mention_pubkeys.clear();
        self.pending_attachments.clear();
        self.unread_counts.remove(&channel_id);

        let draft = self.load_draft_for(&channel_id).unwrap_or_default();
        let placeholder = self
            .active_channel()
            .map(|c| {
                let prefix = if c.kind == ConversationKind::DirectMessage {
                    "@"
                } else {
                    "#"
                };
                format!(
                    "Message {prefix}{}…",
                    channel_display_name(c, self.own_pubkey_hex().as_deref(), &self.profiles)
                )
            })
            .unwrap_or_else(|| "Message channel…".to_string());
        self.composer.update(cx, |input, cx| {
            input.set_placeholder(placeholder, cx);
            input.set_text(draft, cx);
        });

        self.mark_channel_read(&channel_id);
        self.sync_live_subscriptions();
        self.request_refresh(RefreshKind::Active);
        cx.notify();
    }

    fn draft_key(&self, channel_id: &str) -> String {
        format!("{}::{}::", self.active_workspace_id(), channel_id)
    }

    fn load_draft_for(&self, channel_id: &str) -> Option<String> {
        self.workspace_config
            .drafts
            .get(&self.draft_key(channel_id))
            .cloned()
    }

    fn save_active_draft(&mut self, content: &str) {
        let Some(channel_id) = self.active_channel_id.clone() else {
            return;
        };
        let key = self.draft_key(&channel_id);
        if content.is_empty() {
            self.workspace_config.drafts.remove(&key);
        } else {
            self.workspace_config
                .drafts
                .insert(key, content.to_string());
        }
        let _ = self.workspace_config.save(&self.workspace_store_path);
    }

    fn mark_channel_read(&mut self, channel_id: &str) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let frontier = self
            .messages
            .last()
            .map(|m| m.created_at.max(now))
            .unwrap_or(now);
        let ws_id = self.active_workspace_id().to_string();
        let entry = self
            .workspace_config
            .read_frontiers
            .entry(ws_id)
            .or_default();
        let prev = entry.get(channel_id).copied().unwrap_or(0);
        if frontier > prev {
            entry.insert(channel_id.to_string(), frontier);
            let _ = self.workspace_config.save(&self.workspace_store_path);
            self.sync_read_state();
        }
    }

    fn sync_read_state(&self) {
        let Some(private_key) = self.cli.private_key() else {
            return;
        };
        let Some(frontiers) = self
            .workspace_config
            .read_frontiers
            .get(self.active_workspace_id())
        else {
            return;
        };
        let mut contexts = BTreeMap::new();
        for (channel_id, ts) in frontiers {
            contexts.insert(format!("ch:{channel_id}"), *ts);
        }
        self.runtime
            .send(RuntimeCommand::SyncReadState(ReadStateSyncTarget {
                relay_url: self.cli.relay_url().to_string(),
                private_key: Some(private_key),
                auth_tag: self.cli.auth_tag(),
                client_id: self.workspace_config.read_state_client_id.clone(),
                slot_id: self.workspace_config.read_state_slot_id.clone(),
                contexts,
            }));
    }

    pub fn notify_typing(&self, thread_root: Option<String>) {
        let (Some(creds), Some(channel_id)) = (self.credentials(), self.active_channel_id.clone())
        else {
            return;
        };
        self.runtime.send(RuntimeCommand::NotifyTyping {
            creds,
            channel_id,
            thread_root,
        });
    }

    pub fn send_channel_message(&mut self, content: String, cx: &mut Context<Self>) {
        let trimmed = content.trim().to_string();
        if trimmed.is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        let (Some(creds), Some(channel_id)) = (self.credentials(), self.active_channel_id.clone())
        else {
            return;
        };
        if let Some(event_id) = self.editing_message_id.take() {
            self.composer.update(cx, |input, cx| input.clear(cx));
            self.runtime.send(RuntimeCommand::EditMessage {
                creds,
                channel_id,
                event_id,
                content: trimmed,
            });
            cx.notify();
            return;
        }
        let channel_type = self
            .active_channel()
            .map(|c| c.channel_type.clone())
            .unwrap_or_else(|| "stream".to_string());
        let mention_pubkeys: Vec<String> = self
            .pending_mention_pubkeys
            .iter()
            .filter(|(label, _)| trimmed.contains(&format!("@{label}")))
            .map(|(_, pk)| pk.clone())
            .collect();
        let files = std::mem::take(&mut self.pending_attachments);
        self.pending_mention_pubkeys.clear();
        self.composer.update(cx, |input, cx| input.clear(cx));
        self.save_active_draft("");
        self.runtime.send(RuntimeCommand::SendMessage {
            creds,
            channel_id,
            channel_type,
            content: trimmed,
            mention_pubkeys,
            files,
            reply_to: None,
        });
        cx.notify();
    }

    pub fn begin_edit_message(
        &mut self,
        event_id: String,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_message_id = Some(event_id);
        self.composer.update(cx, |input, cx| {
            input.set_text(content, cx);
        });
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_message_id = None;
        let draft = self
            .active_channel_id
            .clone()
            .and_then(|id| self.load_draft_for(&id))
            .unwrap_or_default();
        self.composer
            .update(cx, |input, cx| input.set_text(draft, cx));
        cx.notify();
    }

    pub fn vote_message(
        &mut self,
        event_id: String,
        direction: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(creds) = self.credentials() else {
            return;
        };
        self.runtime.send(RuntimeCommand::VoteMessage {
            creds,
            event_id,
            direction,
        });
        cx.notify();
    }

    pub fn mention_candidates(&self, cx: &App) -> Vec<(String, String)> {
        let text = self.composer.read(cx).text();
        let Some((_, query)) = active_mention_query(text) else {
            return Vec::new();
        };
        let needle = query.to_ascii_lowercase();
        let own_pk = self.own_pubkey_hex();
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for agent in &self.agents {
            let label = if agent.name.trim().is_empty() {
                format_pubkey_label(&agent.pubkey, &self.profiles)
            } else {
                agent.name.clone()
            };
            if (needle.is_empty() || label.to_ascii_lowercase().contains(&needle))
                && seen.insert(agent.pubkey.clone())
            {
                out.push((label, agent.pubkey.clone()));
            }
        }
        for pk in self.profiles.keys() {
            if own_pk.as_deref() == Some(pk.as_str()) {
                continue;
            }
            let label = format_pubkey_label(pk, &self.profiles);
            if (needle.is_empty() || label.to_ascii_lowercase().contains(&needle))
                && seen.insert(pk.clone())
            {
                out.push((label, pk.clone()));
            }
        }
        out.truncate(6);
        out
    }

    pub fn apply_mention(&mut self, label: String, pubkey: String, cx: &mut Context<Self>) {
        let updated = apply_mention_completion(self.composer.read(cx).text(), &label);
        self.pending_mention_pubkeys.insert(label, pubkey);
        self.composer
            .update(cx, |input, cx| input.set_text(updated.clone(), cx));
        self.save_active_draft(&updated);
        cx.notify();
    }

    pub fn submit_attach_file(&mut self, cx: &mut Context<Self>) {
        let path = self.attach_file_input.read(cx).text().trim().to_string();
        if path.is_empty() {
            return;
        }
        if !std::path::Path::new(&path).is_file() {
            self.banner_error = Some(format!("File not found: {path}"));
            cx.notify();
            return;
        }
        if !self.pending_attachments.contains(&path) {
            self.pending_attachments.push(path);
        }
        self.close_modal(cx);
    }

    pub fn send_thread_reply(&mut self, content: String, cx: &mut Context<Self>) {
        let trimmed = content.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let (Some(creds), Some(channel_id), Some(root_id)) = (
            self.credentials(),
            self.active_channel_id.clone(),
            self.active_thread_root_id.clone(),
        ) else {
            return;
        };
        let channel_type = self
            .active_channel()
            .map(|c| c.channel_type.clone())
            .unwrap_or_else(|| "stream".to_string());
        self.thread_composer.update(cx, |input, cx| input.clear(cx));
        self.runtime.send(RuntimeCommand::SendMessage {
            creds,
            channel_id,
            channel_type,
            content: trimmed,
            mention_pubkeys: Vec::new(),
            files: Vec::new(),
            reply_to: Some(root_id),
        });
        cx.notify();
    }

    pub fn open_thread(&mut self, root_id: String, cx: &mut Context<Self>) {
        let (Some(creds), Some(channel_id)) = (self.credentials(), self.active_channel_id.clone())
        else {
            return;
        };
        self.active_thread_root_id = Some(root_id.clone());
        self.right_panel = RightPanel::Thread;
        self.thread_messages.clear();
        self.thread_loading = true;
        self.runtime.send(RuntimeCommand::LoadThread {
            creds,
            channel_id,
            root_id,
        });
        cx.notify();
    }

    pub fn toggle_reaction(&mut self, event_id: String, emoji: String, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        let own_pk = self.own_pubkey_hex().unwrap_or_default();
        let already_reacted = self
            .reactions_by_event
            .get(&event_id)
            .and_then(|list| list.iter().find(|r| r.emoji == emoji))
            .is_some_and(|r| r.pubkeys.iter().any(|pk| pk == &own_pk));
        self.runtime.send(RuntimeCommand::ToggleReaction {
            creds,
            event_id,
            emoji,
            remove: already_reacted,
        });
        cx.notify();
    }

    pub fn delete_message(&mut self, event_id: String, cx: &mut Context<Self>) {
        let (Some(creds), Some(channel_id)) = (self.credentials(), self.active_channel_id.clone())
        else {
            return;
        };
        self.runtime.send(RuntimeCommand::DeleteMessage {
            creds,
            channel_id,
            event_id,
        });
        cx.notify();
    }

    pub fn load_older_messages(&mut self, cx: &mut Context<Self>) {
        if self.loading_older {
            return;
        }
        let (Some(creds), Some(channel_id)) = (self.credentials(), self.active_channel_id.clone())
        else {
            return;
        };
        self.loading_older = true;
        let before = self
            .messages
            .first()
            .map(|m| m.created_at.saturating_sub(1));
        self.runtime.send(RuntimeCommand::LoadOlderMessages {
            creds,
            channel_id,
            cursor: self.window_next_cursor.clone(),
            before_created_at: before,
        });
        cx.notify();
    }

    pub fn toggle_channel_star(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        let enabled = if self.starred_channel_ids.contains(&channel_id) {
            self.starred_channel_ids.remove(&channel_id);
            false
        } else {
            self.starred_channel_ids.insert(channel_id.clone());
            true
        };
        self.runtime.send(RuntimeCommand::SetChannelPreference {
            creds,
            kind: ChannelPreferenceKind::Stars,
            channel_id,
            enabled,
        });
        cx.notify();
    }

    pub fn toggle_channel_mute(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        let enabled = if self.muted_channel_ids.contains(&channel_id) {
            self.muted_channel_ids.remove(&channel_id);
            false
        } else {
            self.muted_channel_ids.insert(channel_id.clone());
            true
        };
        self.runtime.send(RuntimeCommand::SetChannelPreference {
            creds,
            kind: ChannelPreferenceKind::Mutes,
            channel_id,
            enabled,
        });
        cx.notify();
    }

    pub fn join_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        self.pending_select_channel_id = Some(channel_id.clone());
        self.channel_scope = ChannelScope::Conversations;
        self.runtime
            .send(RuntimeCommand::JoinChannel { creds, channel_id });
        self.request_refresh(RefreshKind::Full);
        cx.notify();
    }

    pub fn open_agents_panel(&mut self, cx: &mut Context<Self>) {
        if self.right_panel == RightPanel::Agents {
            self.right_panel = RightPanel::None;
            cx.notify();
            return;
        }
        self.right_panel = RightPanel::Agents;
        self.agents_loading = true;
        if let Some(private_key) = self.cli.private_key() {
            self.runtime
                .send(RuntimeCommand::RequestAgents(AgentRefreshTarget {
                    relay_url: self.cli.relay_url().to_string(),
                    private_key: Some(private_key),
                    auth_tag: self.cli.auth_tag(),
                }));
        }
        cx.notify();
    }

    pub fn open_search_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right_panel == RightPanel::Search {
            self.right_panel = RightPanel::None;
            cx.notify();
            return;
        }
        self.right_panel = RightPanel::Search;
        window.focus(&self.search_input.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            self.search_results.clear();
            cx.notify();
            return;
        }
        let Some(creds) = self.credentials() else {
            return;
        };
        self.search_loading = true;
        self.runtime.send(RuntimeCommand::SearchMessages {
            creds,
            query: trimmed,
        });
        cx.notify();
    }

    pub fn open_dm_with(&mut self, pubkey: String, cx: &mut Context<Self>) {
        let Some(creds) = self.credentials() else {
            return;
        };
        self.close_modal(cx);
        self.runtime.send(RuntimeCommand::OpenDm { creds, pubkey });
        cx.notify();
    }

    pub fn cycle_presence(&mut self, cx: &mut Context<Self>) {
        self.presence = self.presence.next();
        if let Some(creds) = self.credentials() {
            self.runtime.send(RuntimeCommand::SetPresence {
                creds,
                status: self.presence,
            });
        }
        cx.notify();
    }

    pub fn open_modal(&mut self, modal: ActiveModal, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = modal;
        match modal {
            ActiveModal::QuickSwitcher => {
                self.quick_switcher_input.update(cx, |i, cx| i.clear(cx));
                window.focus(&self.quick_switcher_input.focus_handle(cx), cx);
            }
            ActiveModal::CreateChannel => {
                self.create_channel_name.update(cx, |i, cx| i.clear(cx));
                self.create_channel_desc.update(cx, |i, cx| i.clear(cx));
                self.create_channel_is_private = false;
                self.create_channel_is_forum = false;
                window.focus(&self.create_channel_name.focus_handle(cx), cx);
            }
            ActiveModal::NewDm => {
                self.new_dm_input.update(cx, |i, cx| i.clear(cx));
                window.focus(&self.new_dm_input.focus_handle(cx), cx);
            }
            ActiveModal::AddWorkspace => {
                self.new_workspace_name.update(cx, |i, cx| i.clear(cx));
                self.new_workspace_relay.update(cx, |i, cx| i.clear(cx));
                window.focus(&self.new_workspace_name.focus_handle(cx), cx);
            }
            ActiveModal::AttachFile => {
                self.attach_file_input.update(cx, |i, cx| i.clear(cx));
                window.focus(&self.attach_file_input.focus_handle(cx), cx);
            }
            ActiveModal::None => {}
        }
        cx.notify();
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.modal = ActiveModal::None;
        cx.notify();
    }

    pub fn submit_create_channel(&mut self, cx: &mut Context<Self>) {
        let name = self.create_channel_name.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.banner_error = Some("Channel name cannot be empty.".to_string());
            cx.notify();
            return;
        }
        let Some(creds) = self.credentials() else {
            return;
        };
        let description = self.create_channel_desc.read(cx).text().trim().to_string();
        let options = CreateChannelOptions {
            name,
            channel_type: if self.create_channel_is_forum {
                "forum".to_string()
            } else {
                "stream".to_string()
            },
            visibility: if self.create_channel_is_private {
                "private".to_string()
            } else {
                "open".to_string()
            },
            join_policy: "member".to_string(),
            description,
            ttl: None,
        };
        self.close_modal(cx);
        self.runtime
            .send(RuntimeCommand::CreateChannel { creds, options });
    }

    pub fn submit_new_dm(&mut self, cx: &mut Context<Self>) {
        let raw = self.new_dm_input.read(cx).text().trim().to_string();
        if raw.is_empty() {
            return;
        }
        self.open_dm_with(raw, cx);
    }

    pub fn submit_add_workspace(&mut self, cx: &mut Context<Self>) {
        let name = self.new_workspace_name.read(cx).text().trim().to_string();
        let relay = self.new_workspace_relay.read(cx).text().trim().to_string();
        if relay.is_empty() || (!relay.starts_with("http://") && !relay.starts_with("https://")) {
            self.banner_error = Some("Enter a valid http:// or https:// relay URL.".to_string());
            cx.notify();
            return;
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let display_name = if name.is_empty() {
            crate::state::relay_host_label(&relay)
        } else {
            name
        };
        self.workspace_config.workspaces.push(TuiWorkspace {
            id: id.clone(),
            name: display_name,
            relay,
            repos_dir: None,
            auth_tag: None,
        });
        let _ = self.workspace_config.save(&self.workspace_store_path);
        self.close_modal(cx);
        self.switch_workspace(id, cx);
    }

    fn select_first_quick_switcher_match(&mut self, cx: &mut Context<Self>) {
        let query = self
            .quick_switcher_input
            .read(cx)
            .text()
            .trim()
            .to_ascii_lowercase();
        let own_pk = self.own_pubkey_hex();
        if let Some(channel) = self.channels.iter().find(|c| {
            !c.archived
                && (query.is_empty()
                    || channel_display_name(c, own_pk.as_deref(), &self.profiles)
                        .to_ascii_lowercase()
                        .contains(&query))
        }) {
            let id = channel.id.clone();
            self.close_modal(cx);
            self.select_channel(id, cx);
        }
    }

    fn prune_expired_typing(&mut self) {
        let cutoff = Duration::from_secs(6);
        self.typing_users.retain(|_, seen| seen.elapsed() < cutoff);
    }

    pub fn active_typing_label(&self) -> Option<String> {
        let cutoff = Duration::from_secs(6);
        let own_pk = self.own_pubkey_hex();
        let names: Vec<String> = self
            .typing_users
            .iter()
            .filter(|(pk, seen)| seen.elapsed() < cutoff && own_pk.as_deref() != Some(pk.as_str()))
            .map(|(pk, _)| format_pubkey_label(pk, &self.profiles))
            .collect();
        match names.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is typing…")),
            [a, b] => Some(format!("{a} and {b} are typing…")),
            many => Some(format!("{} people are typing…", many.len())),
        }
    }

    fn hydrate_missing_profiles(&self, pubkeys: BTreeSet<String>) {
        let missing: BTreeSet<String> = pubkeys
            .into_iter()
            .filter(|pk| !pk.is_empty() && !self.profiles.contains_key(pk))
            .collect();
        if missing.is_empty() {
            return;
        }
        let Some(private_key) = self.cli.private_key() else {
            return;
        };
        self.runtime
            .send(RuntimeCommand::RequestHydrate(HydrateTarget {
                relay_url: self.cli.relay_url().to_string(),
                private_key: Some(private_key),
                auth_tag: self.cli.auth_tag(),
                selected_message_id: None,
                author_pubkeys: missing,
                known_author_pubkeys: self.profiles.keys().cloned().collect(),
            }));
    }

    fn handle_runtime_event(&mut self, event: RuntimeEvent, cx: &mut Context<Self>) {
        self.prune_expired_typing();
        match event {
            RuntimeEvent::WorkspaceActivated {
                relay_url,
                status,
                warning,
            } => {
                if relay_url != self.cli.relay_url() {
                    return;
                }
                self.sync_status = status;
                if let Some(warning) = warning {
                    self.banner_notice = Some(warning);
                }
                self.request_refresh(RefreshKind::Full);
                self.sync_live_subscriptions();
            }
            RuntimeEvent::LocalRelay(local_event) => match local_event {
                LocalRelayEvent::Status(status) => {
                    self.sync_status = Some(status);
                }
                LocalRelayEvent::Stored { count, scope } if count > 0 => match scope {
                    LocalRefreshScope::Full => self.request_refresh(RefreshKind::Full),
                    LocalRefreshScope::Active | LocalRefreshScope::Passive => {
                        self.request_refresh(RefreshKind::Active);
                    }
                },
                LocalRelayEvent::Stored { .. } => {}
                LocalRelayEvent::Warning(warning) => {
                    self.banner_notice = Some(warning);
                }
            },
            RuntimeEvent::Live(live_event) => match live_event {
                LiveEvent::Message(view) => {
                    let message: Message = view.into();
                    let mut pks = BTreeSet::new();
                    for pk in
                        timeline_profile_pubkeys(message.kind, &message.pubkey, &message.content)
                    {
                        pks.insert(pk);
                    }
                    self.hydrate_missing_profiles(pks);

                    if self.active_channel_id.as_deref() == Some(message.channel_id.as_str()) {
                        self.typing_users.remove(&message.pubkey);
                        if let Some(root_id) = message.thread_root_id.clone() {
                            let summary = self.thread_summaries.entry(root_id.clone()).or_default();
                            summary.reply_count += 1;
                            summary.last_reply_at = Some(message.created_at);
                            if self.active_thread_root_id.as_deref() == Some(root_id.as_str()) {
                                self.thread_messages =
                                    merge_messages_sorted(&self.thread_messages, vec![message]);
                            }
                        } else {
                            self.messages = merge_messages_sorted(&self.messages, vec![message]);
                            if let Some(ch_id) = self.active_channel_id.clone() {
                                self.mark_channel_read(&ch_id);
                            }
                        }
                    } else if !message.channel_id.is_empty() {
                        *self.unread_counts.entry(message.channel_id).or_insert(0) += 1;
                    }
                }
                LiveEvent::Edit {
                    target_id,
                    content,
                    created_at,
                    event_id,
                    ..
                } => {
                    for list in [&mut self.messages, &mut self.thread_messages] {
                        if let Some(msg) = list.iter_mut().find(|m| m.id == target_id) {
                            msg.content = content.clone();
                            msg.edited_at = Some(created_at);
                            msg.edit_event_id = Some(event_id.clone());
                        }
                    }
                }
                LiveEvent::Delete { target_ids, .. } => {
                    let targets: BTreeSet<String> = target_ids.into_iter().collect();
                    self.messages.retain(|m| !targets.contains(&m.id));
                    self.thread_messages.retain(|m| !targets.contains(&m.id));
                }
                LiveEvent::Typing { pubkey, .. } => {
                    self.typing_users.insert(pubkey, Instant::now());
                }
                LiveEvent::ReactionsChanged { target_ids } => {
                    if let Some(creds) = self.credentials() {
                        for event_id in target_ids {
                            if self.messages.iter().any(|m| m.id == event_id)
                                || self.thread_messages.iter().any(|m| m.id == event_id)
                            {
                                self.runtime.send(RuntimeCommand::LoadReactions {
                                    creds: creds.clone(),
                                    event_id,
                                });
                            }
                        }
                    }
                }
                LiveEvent::MembershipNotice { .. } | LiveEvent::WorkspaceChanged => {
                    self.request_refresh(RefreshKind::Full);
                }
                LiveEvent::Notice(notice) => {
                    self.banner_notice = Some(notice);
                }
                LiveEvent::Error(error) => {
                    self.banner_error = Some(error);
                }
            },
            RuntimeEvent::Refresh(refresh_event) => match refresh_event {
                RefreshEvent::Primary { result, .. } => match *result {
                    Ok(data) => {
                        for profile in data.profiles {
                            self.profiles.insert(profile.pubkey.clone(), profile);
                        }
                        if let Some(Ok(sidebar)) = data.sidebar {
                            self.channels = sidebar.channels;
                            if let Some(pending) = self.pending_select_channel_id.take() {
                                if self.channels.iter().any(|c| c.id == pending) {
                                    self.select_channel(pending, cx);
                                    return;
                                }
                            }
                            if self.active_channel_id.is_none() {
                                if let Some(first_id) = self
                                    .channels
                                    .iter()
                                    .find(|c| !c.archived)
                                    .map(|c| c.id.clone())
                                {
                                    self.select_channel(first_id, cx);
                                    return;
                                }
                            }
                        } else if let Some(Err(error)) = data.sidebar {
                            self.banner_error = Some(error);
                        }
                        if let Some(starred) = data.starred_channel_ids {
                            self.starred_channel_ids = starred;
                        }
                        if let Some(muted) = data.muted_channel_ids {
                            self.muted_channel_ids = muted;
                        }
                        if let Some(sections) = data.channel_sections {
                            self.channel_sections = sections;
                        }
                        if let Some(unreads) = data.unread_counts {
                            self.unread_counts = unreads;
                            if let Some(active_id) = &self.active_channel_id {
                                self.unread_counts.remove(active_id);
                            }
                        }
                        if data.channel_detail_id == self.active_channel_id {
                            if let Some(Ok(detail)) = data.channel_detail {
                                self.active_channel_detail = detail;
                            }
                            if let Some(Ok(members)) = data.channel_members {
                                self.active_channel_members = members;
                                let pks: BTreeSet<String> = self
                                    .active_channel_members
                                    .iter()
                                    .map(|m| m.pubkey.clone())
                                    .collect();
                                self.hydrate_missing_profiles(pks);
                                self.sync_live_subscriptions();
                            }
                        }
                        if data.message_channel_id == self.active_channel_id {
                            if let Some(Ok(messages)) = data.messages {
                                let top_level: Vec<Message> = messages
                                    .into_iter()
                                    .filter(|m| m.thread_root_id.is_none())
                                    .collect();
                                self.messages = top_level;
                                let mut pks = BTreeSet::new();
                                for msg in &self.messages {
                                    for pk in timeline_profile_pubkeys(
                                        msg.kind,
                                        &msg.pubkey,
                                        &msg.content,
                                    ) {
                                        pks.insert(pk);
                                    }
                                }
                                self.hydrate_missing_profiles(pks);
                                if let Some(ch_id) = self.active_channel_id.clone() {
                                    self.mark_channel_read(&ch_id);
                                }
                            } else if let Some(Err(error)) = data.messages {
                                self.banner_error = Some(error);
                            }
                            if let Some(window) = data.channel_window {
                                self.thread_summaries = window.summaries;
                                self.window_has_more = window.has_more;
                                self.window_next_cursor = window.next_cursor;
                            }
                        }
                        if let (Some(event_id), Some(Ok(reactions))) =
                            (data.reaction_event_id, data.reactions)
                        {
                            self.reactions_by_event.insert(event_id, reactions);
                        }
                    }
                    Err(error) => {
                        self.banner_error = Some(error);
                    }
                },
                RefreshEvent::Hydrate { result, .. } => {
                    for profile in result.profiles {
                        self.profiles.insert(profile.pubkey.clone(), profile);
                    }
                }
            },
            RuntimeEvent::Agents(AgentRefreshEvent { result, .. }) => {
                self.agents_loading = false;
                match result {
                    Ok(data) => match data.agents {
                        Ok(agents) => self.agents = agents,
                        Err(error) => {
                            self.banner_error = Some(format!("Agent refresh failed: {error}"));
                        }
                    },
                    Err(error) => {
                        self.banner_error = Some(format!("Agent refresh failed: {error}"));
                    }
                }
            }
            RuntimeEvent::ReadState(event) => {
                if let Err(error) = event.result {
                    self.banner_notice = Some(format!("Read state sync deferred: {error}"));
                }
            }
            RuntimeEvent::MessageSent {
                channel_id,
                reply_to,
                result,
            } => match result {
                Ok(()) => {
                    if let Some(root_id) = reply_to {
                        if let Some(creds) = self.credentials() {
                            self.runtime.send(RuntimeCommand::LoadThread {
                                creds,
                                channel_id,
                                root_id,
                            });
                        }
                    } else {
                        self.request_refresh(RefreshKind::Active);
                    }
                }
                Err(error) => {
                    self.banner_error = Some(format!("Send failed: {error}"));
                }
            },
            RuntimeEvent::MessageEdited {
                channel_id,
                event_id,
                content,
                result,
            } => match result {
                Ok(()) => {
                    if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or_default();
                        for list in [&mut self.messages, &mut self.thread_messages] {
                            if let Some(msg) = list.iter_mut().find(|m| m.id == event_id) {
                                msg.content = content.clone();
                                msg.edited_at = Some(now);
                            }
                        }
                    }
                    self.banner_notice = Some("Message updated".to_string());
                }
                Err(error) => {
                    self.banner_error = Some(format!("Edit failed: {error}"));
                }
            },
            RuntimeEvent::MessageDeleted {
                channel_id,
                event_id,
                result,
            } => match result {
                Ok(()) => {
                    if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
                        self.messages.retain(|m| m.id != event_id);
                        self.thread_messages.retain(|m| m.id != event_id);
                    }
                }
                Err(error) => {
                    self.banner_error = Some(format!("Delete failed: {error}"));
                }
            },
            RuntimeEvent::ReactionsLoaded {
                event_id,
                reactions,
            } => {
                if let Ok(list) = reactions {
                    self.reactions_by_event.insert(event_id, list);
                }
            }
            RuntimeEvent::OlderMessagesLoaded {
                channel_id,
                messages,
                window,
                profiles,
            } => {
                self.loading_older = false;
                for profile in profiles {
                    self.profiles.insert(profile.pubkey.clone(), profile);
                }
                if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
                    match messages {
                        Ok(older) => {
                            let top_level: Vec<Message> = older
                                .into_iter()
                                .filter(|m| m.thread_root_id.is_none())
                                .collect();
                            self.messages = merge_messages_sorted(&self.messages, top_level);
                            if let Some(meta) = window {
                                for (k, v) in meta.summaries {
                                    self.thread_summaries.insert(k, v);
                                }
                                self.window_has_more = meta.has_more;
                                self.window_next_cursor = meta.next_cursor;
                            } else {
                                self.window_has_more = false;
                                self.window_next_cursor = None;
                            }
                        }
                        Err(error) => {
                            self.banner_error = Some(format!("Load older failed: {error}"));
                        }
                    }
                }
            }
            RuntimeEvent::ThreadLoaded {
                channel_id,
                root_id,
                messages,
                profiles,
            } => {
                self.thread_loading = false;
                for profile in profiles {
                    self.profiles.insert(profile.pubkey.clone(), profile);
                }
                if self.active_channel_id.as_deref() == Some(channel_id.as_str())
                    && self.active_thread_root_id.as_deref() == Some(root_id.as_str())
                {
                    match messages {
                        Ok(list) => {
                            self.thread_messages = merge_messages_sorted(&[], list);
                        }
                        Err(error) => {
                            self.banner_error = Some(format!("Load thread failed: {error}"));
                        }
                    }
                }
            }
            RuntimeEvent::ChannelCreated {
                name,
                channel_id,
                error,
            } => {
                if let Some(error) = error {
                    self.banner_error = Some(format!("Create #{name} failed: {error}"));
                } else {
                    self.banner_notice = Some(format!("Created #{name}"));
                    self.pending_select_channel_id = channel_id;
                    self.request_refresh(RefreshKind::Full);
                }
            }
            RuntimeEvent::DmOpened { channel_id, error } => {
                if let Some(error) = error {
                    self.banner_error = Some(format!("Open DM failed: {error}"));
                } else {
                    self.pending_select_channel_id = channel_id;
                    self.channel_scope = ChannelScope::Conversations;
                    self.request_refresh(RefreshKind::Full);
                }
            }
            RuntimeEvent::SearchResults {
                query,
                messages,
                profiles,
            } => {
                if query != self.search_input.read(cx).text().trim() {
                    return;
                }
                self.search_loading = false;
                for profile in profiles {
                    self.profiles.insert(profile.pubkey.clone(), profile);
                }
                match messages {
                    Ok(results) => self.search_results = results,
                    Err(error) => {
                        self.banner_error = Some(format!("Search failed: {error}"));
                    }
                }
            }
            RuntimeEvent::Notice(notice) => {
                self.banner_notice = Some(notice);
            }
            RuntimeEvent::Error(error) => {
                self.banner_error = Some(error);
            }
            RuntimeEvent::SafetyTick => {
                if self.onboarding.is_none() {
                    self.request_refresh(RefreshKind::Active);
                }
            }
        }
        cx.notify();
    }

    pub fn own_npub_short(&self) -> String {
        let Some(pk_hex) = self.own_pubkey_hex() else {
            return "no key".to_string();
        };
        format_pubkey_label(&pk_hex, &self.profiles)
    }

    pub fn validate_private_key(raw: &str) -> Result<String, String> {
        Keys::parse(raw)
            .map(|keys| keys.secret_key().to_secret_hex())
            .map_err(|error| error.to_string())
    }
}

impl Render for BuzzDesktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(onboarding) = &self.onboarding {
            return div()
                .size_full()
                .child(onboarding.clone())
                .into_any_element();
        }

        let palette = theme::current(cx);
        div()
            .id("buzz-desktop-root")
            .size_full()
            .bg(theme::color(palette.bg_main))
            .text_color(theme::color(palette.text_primary))
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &OpenQuickSwitcher, window, cx| {
                this.open_modal(ActiveModal::QuickSwitcher, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RefreshNow, _window, cx| {
                this.request_refresh(RefreshKind::Full);
                this.banner_notice = Some("Refreshing workspace…".to_string());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseOverlay, _window, cx| {
                if this.modal != ActiveModal::None {
                    this.close_modal(cx);
                } else if this.right_panel != RightPanel::None {
                    this.right_panel = RightPanel::None;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleAgentsPanel, _window, cx| {
                this.open_agents_panel(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchPanel, window, cx| {
                this.open_search_panel(window, cx);
            }))
            .relative()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(self.render_workspace_rail(cx))
            .child(self.render_sidebar(cx))
            .child(self.render_timeline(window, cx))
            .when(self.right_panel != RightPanel::None, |el| {
                el.child(self.render_right_panel(cx))
            })
            .when(self.modal != ActiveModal::None, |el| {
                el.child(self.render_modal_overlay(cx))
            })
            .into_any_element()
    }
}
