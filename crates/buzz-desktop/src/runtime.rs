use std::collections::BTreeSet;
use std::time::Duration;

use buzz_app_core::client::app_data::ChannelPreferenceStoreKind;
use buzz_app_core::client::{
    timeline_profile_pubkeys, AgentTurnMetric, CanvasDocument, ChannelMessageSurface,
    ChannelPreferenceKind, Contact, CreateChannelOptions, GitIssue, GitPatch, GitPullRequest,
    ListNotesOptions, LongFormNoteOptions, MemoryEntry, Message, ModerationReport, Note,
    NoteAuthor, PresenceStatus, ProfileField, Reaction, Reminder, ReminderTarget, RepoProject,
    TuiRelayClient, UserProfile, UserStatus, WindowCursor, Workflow, WorkflowRun,
    CHANNEL_WINDOW_PAGE_LIMIT,
};
use buzz_app_core::live::{
    LiveChannelTarget, LiveEvent, LiveRuntime, LiveUpdate, LiveWorkspaceTarget, TypingRuntime,
};
use buzz_app_core::local_relay::{self, LocalRelayEvent, SyncStatus};
use buzz_app_core::refresh::{
    AgentRefreshEvent, AgentRefreshRuntime, AgentRefreshTarget, ChannelWindowMeta, HydrateTarget,
    ReadStateSyncEvent, ReadStateSyncRuntime, ReadStateSyncTarget, RefreshEvent, RefreshKind,
    RefreshRuntime, RefreshTarget,
};
use nostr::Keys;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

#[derive(Clone, Debug)]
pub struct WorkspaceCredentials {
    pub relay_url: String,
    pub private_key: String,
    pub auth_tag: Option<String>,
}

#[derive(Debug)]
pub enum RuntimeCommand {
    ActivateWorkspace {
        creds: WorkspaceCredentials,
    },
    SyncLive {
        channel: Option<LiveChannelTarget>,
        workspace: Option<LiveWorkspaceTarget>,
    },
    RequestRefresh {
        kind: RefreshKind,
        target: RefreshTarget,
    },
    RequestHydrate(HydrateTarget),
    RequestAgents(AgentRefreshTarget),
    SyncReadState(ReadStateSyncTarget),
    NotifyTyping {
        creds: WorkspaceCredentials,
        channel_id: String,
        thread_root: Option<String>,
    },
    SendMessage {
        creds: WorkspaceCredentials,
        channel_id: String,
        channel_type: String,
        content: String,
        mention_pubkeys: Vec<String>,
        files: Vec<String>,
        reply_to: Option<String>,
    },
    EditMessage {
        creds: WorkspaceCredentials,
        channel_id: String,
        event_id: String,
        content: String,
    },
    VoteMessage {
        creds: WorkspaceCredentials,
        event_id: String,
        direction: &'static str,
    },
    DeleteMessage {
        creds: WorkspaceCredentials,
        channel_id: String,
        event_id: String,
    },
    ToggleReaction {
        creds: WorkspaceCredentials,
        event_id: String,
        emoji: String,
        remove: bool,
    },
    LoadOlderMessages {
        creds: WorkspaceCredentials,
        channel_id: String,
        cursor: Option<WindowCursor>,
        before_created_at: Option<u64>,
    },
    LoadThread {
        creds: WorkspaceCredentials,
        channel_id: String,
        root_id: String,
    },
    LoadReactions {
        creds: WorkspaceCredentials,
        event_id: String,
    },
    CreateChannel {
        creds: WorkspaceCredentials,
        options: CreateChannelOptions,
    },
    OpenDm {
        creds: WorkspaceCredentials,
        pubkey: String,
    },
    JoinChannel {
        creds: WorkspaceCredentials,
        channel_id: String,
    },
    SetChannelPreference {
        creds: WorkspaceCredentials,
        kind: ChannelPreferenceKind,
        channel_id: String,
        enabled: bool,
    },
    SearchMessages {
        creds: WorkspaceCredentials,
        query: String,
    },
    SetPresence {
        creds: WorkspaceCredentials,
        status: PresenceStatus,
    },
    LoadFeed {
        creds: WorkspaceCredentials,
        feed_type: Option<&'static str>,
    },
    LoadPulse {
        creds: WorkspaceCredentials,
        mine_only: bool,
    },
    PublishPulseNote {
        creds: WorkspaceCredentials,
        content: String,
    },
    LoadCanvas {
        creds: WorkspaceCredentials,
        channel_id: String,
    },
    SaveCanvas {
        creds: WorkspaceCredentials,
        channel_id: String,
        content: String,
    },
    LoadWorkflows {
        creds: WorkspaceCredentials,
        channel_id: String,
    },
    LoadWorkflowRuns {
        creds: WorkspaceCredentials,
        workflow_id: String,
    },
    TriggerWorkflow {
        creds: WorkspaceCredentials,
        workflow_id: String,
    },
    LoadRepos {
        creds: WorkspaceCredentials,
    },
    LoadRepoDetails {
        creds: WorkspaceCredentials,
        repo_owner: String,
        repo_id: String,
    },
    LoadNotes {
        creds: WorkspaceCredentials,
        mine_only: bool,
    },
    SaveNote {
        creds: WorkspaceCredentials,
        options: LongFormNoteOptions,
    },
    DeleteNote {
        creds: WorkspaceCredentials,
        slug: String,
    },
    LoadReminders {
        creds: WorkspaceCredentials,
    },
    CreateReminder {
        creds: WorkspaceCredentials,
        note: String,
        not_before: u64,
        target: ReminderTarget,
    },
    CompleteReminder {
        creds: WorkspaceCredentials,
        reminder: Reminder,
    },
    CancelReminder {
        creds: WorkspaceCredentials,
        reminder: Reminder,
    },
    LoadProfileView {
        creds: WorkspaceCredentials,
    },
    UpdateProfileField {
        creds: WorkspaceCredentials,
        field: ProfileField,
        value: String,
    },
    UpdateUserStatus {
        creds: WorkspaceCredentials,
        emoji: String,
        text: String,
    },
    DismissModerationReport {
        creds: WorkspaceCredentials,
        report_id: String,
    },
    LoadAgentMemory {
        creds: WorkspaceCredentials,
        agent_pubkey: String,
    },
    LoadAgentMemoryBody {
        creds: WorkspaceCredentials,
        agent_pubkey: String,
        slug: String,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum RuntimeEvent {
    WorkspaceActivated {
        relay_url: String,
        status: Option<SyncStatus>,
        warning: Option<String>,
    },
    LocalRelay(LocalRelayEvent),
    Live(LiveEvent),
    Refresh(RefreshEvent),
    Agents(AgentRefreshEvent),
    ReadState(ReadStateSyncEvent),
    MessageSent {
        channel_id: String,
        reply_to: Option<String>,
        result: Result<(), String>,
    },
    MessageEdited {
        channel_id: String,
        event_id: String,
        content: String,
        result: Result<(), String>,
    },
    MessageDeleted {
        channel_id: String,
        event_id: String,
        result: Result<(), String>,
    },
    ReactionsLoaded {
        event_id: String,
        reactions: Result<Vec<Reaction>, String>,
    },
    OlderMessagesLoaded {
        channel_id: String,
        messages: Result<Vec<Message>, String>,
        window: Option<ChannelWindowMeta>,
        profiles: Vec<UserProfile>,
    },
    ThreadLoaded {
        channel_id: String,
        root_id: String,
        messages: Result<Vec<Message>, String>,
        profiles: Vec<UserProfile>,
    },
    ChannelCreated {
        name: String,
        channel_id: Option<String>,
        error: Option<String>,
    },
    DmOpened {
        channel_id: Option<String>,
        error: Option<String>,
    },
    SearchResults {
        query: String,
        messages: Result<Vec<Message>, String>,
        profiles: Vec<UserProfile>,
    },
    FeedLoaded {
        messages: Result<Vec<Message>, String>,
        profiles: Vec<UserProfile>,
    },
    PulseLoaded {
        messages: Result<Vec<Message>, String>,
        profiles: Vec<UserProfile>,
    },
    CanvasLoaded {
        channel_id: String,
        canvas: Result<CanvasDocument, String>,
    },
    WorkflowsLoaded {
        channel_id: String,
        workflows: Result<Vec<Workflow>, String>,
    },
    WorkflowRunsLoaded {
        workflow_id: String,
        runs: Result<Vec<WorkflowRun>, String>,
    },
    ReposLoaded {
        repos: Result<Vec<RepoProject>, String>,
    },
    RepoDetailsLoaded {
        repo_id: String,
        issues: Result<Vec<GitIssue>, String>,
        prs: Result<Vec<GitPullRequest>, String>,
        patches: Result<Vec<GitPatch>, String>,
    },
    NotesLoaded {
        notes: Result<Vec<Note>, String>,
    },
    RemindersLoaded {
        reminders: Result<Vec<Reminder>, String>,
    },
    ProfileViewLoaded {
        profile: Option<UserProfile>,
        status: Option<UserStatus>,
        contacts: Vec<Contact>,
        reports: Vec<ModerationReport>,
        metrics: Vec<AgentTurnMetric>,
    },
    AgentMemoryLoaded {
        agent_pubkey: String,
        entries: Result<Vec<MemoryEntry>, String>,
    },
    AgentMemoryBodyLoaded {
        agent_pubkey: String,
        slug: String,
        body: Result<String, String>,
    },
    Notice(String),
    Error(String),
    SafetyTick,
}

pub struct DesktopRuntime {
    cmd_tx: UnboundedSender<RuntimeCommand>,
    event_rx: async_channel::Receiver<RuntimeEvent>,
    _runtime: tokio::runtime::Runtime,
}

impl DesktopRuntime {
    pub fn start(refresh_interval_secs: u64) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("buzz-desktop-tokio")
            .build()?;
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = async_channel::unbounded();

        runtime.spawn(run_actor(cmd_rx, event_tx, refresh_interval_secs));

        Ok(Self {
            cmd_tx,
            event_rx,
            _runtime: runtime,
        })
    }

    pub fn send(&self, command: RuntimeCommand) {
        let _ = self.cmd_tx.send(command);
    }

    pub fn events(&self) -> async_channel::Receiver<RuntimeEvent> {
        self.event_rx.clone()
    }
}

impl Drop for DesktopRuntime {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(RuntimeCommand::Shutdown);
        local_relay::deactivate();
    }
}

fn build_client(creds: &WorkspaceCredentials) -> Result<TuiRelayClient, String> {
    TuiRelayClient::new(
        creds.relay_url.clone(),
        &creds.private_key,
        creds.auth_tag.clone(),
    )
    .map_err(|error| error.to_string())
}

async fn hydrate_message_profiles(
    client: &TuiRelayClient,
    messages: &[Message],
) -> Vec<UserProfile> {
    let mut pubkeys = BTreeSet::new();
    for message in messages {
        for pk in timeline_profile_pubkeys(message.kind, &message.pubkey, &message.content) {
            pubkeys.insert(pk);
        }
    }
    if pubkeys.is_empty() {
        return Vec::new();
    }
    let list: Vec<String> = pubkeys.into_iter().collect();
    client.user_profiles(&list).await.unwrap_or_default()
}

async fn run_actor(
    mut cmd_rx: UnboundedReceiver<RuntimeCommand>,
    event_tx: async_channel::Sender<RuntimeEvent>,
    refresh_interval_secs: u64,
) {
    let (live_tx, mut live_rx) = mpsc::unbounded_channel::<LiveUpdate>();
    let (refresh_tx, mut refresh_rx) = mpsc::unbounded_channel::<RefreshEvent>();
    let (agent_tx, mut agent_rx) = mpsc::unbounded_channel::<AgentRefreshEvent>();
    let (read_state_tx, mut read_state_rx) = mpsc::unbounded_channel::<ReadStateSyncEvent>();

    let mut live_runtime = LiveRuntime::new(None, None, live_tx);
    let mut refresh_runtime = RefreshRuntime::new(refresh_tx);
    let mut agent_runtime = AgentRefreshRuntime::new(agent_tx);
    let mut read_state_runtime = ReadStateSyncRuntime::new(read_state_tx);
    let mut typing_runtime = TypingRuntime::default();
    let mut local_relay_forwarder: Option<JoinHandle<()>> = None;

    let mut safety_interval = (refresh_interval_secs > 0)
        .then(|| tokio::time::interval(Duration::from_secs(refresh_interval_secs)));
    if let Some(interval) = safety_interval.as_mut() {
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
    }

    loop {
        tokio::select! {
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                match cmd {
                    RuntimeCommand::Shutdown => {
                        live_runtime.stop();
                        refresh_runtime.stop();
                        agent_runtime.stop();
                        read_state_runtime.stop();
                        if let Some(handle) = local_relay_forwarder.take() {
                            handle.abort();
                        }
                        local_relay::deactivate();
                        break;
                    }
                    RuntimeCommand::ActivateWorkspace { creds } => {
                        if let Some(handle) = local_relay_forwarder.take() {
                            handle.abort();
                        }
                        live_runtime.update_credentials(
                            Some(creds.private_key.clone()),
                            creds.auth_tag.clone(),
                        );
                        let pubkey_hex = Keys::parse(&creds.private_key)
                            .map(|keys| keys.public_key().to_hex())
                            .ok();
                        let (status, warning) = if !local_relay::enabled() {
                            (None, None)
                        } else if let Some(pk_hex) = pubkey_hex {
                            match local_relay::activate(&creds.relay_url, &pk_hex).await {
                                Ok(runtime) => {
                                    let status = runtime.status();
                                    let mut rx = runtime.subscribe();
                                    let tx = event_tx.clone();
                                    local_relay_forwarder = Some(tokio::spawn(async move {
                                        loop {
                                            match rx.recv().await {
                                                Ok(ev) => {
                                                    let _ = tx
                                                        .send(RuntimeEvent::LocalRelay(ev))
                                                        .await;
                                                }
                                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                                            }
                                        }
                                    }));
                                    (Some(status), None)
                                }
                                Err(warning) => (None, Some(warning)),
                            }
                        } else {
                            (None, Some("Invalid identity key".to_string()))
                        };
                        let _ = event_tx
                            .send(RuntimeEvent::WorkspaceActivated {
                                relay_url: creds.relay_url,
                                status,
                                warning,
                            })
                            .await;
                    }
                    RuntimeCommand::SyncLive { channel, workspace } => {
                        live_runtime.sync_active_channel(channel);
                        live_runtime.sync_workspace(workspace);
                    }
                    RuntimeCommand::RequestRefresh { kind, target } => {
                        refresh_runtime.request_primary(kind, target);
                    }
                    RuntimeCommand::RequestHydrate(target) => {
                        refresh_runtime.request_hydrate(target);
                    }
                    RuntimeCommand::RequestAgents(target) => {
                        agent_runtime.request(target);
                    }
                    RuntimeCommand::SyncReadState(target) => {
                        read_state_runtime.request(target);
                    }
                    RuntimeCommand::NotifyTyping { creds, channel_id, thread_root } => {
                        if let Ok(client) = build_client(&creds) {
                            typing_runtime.notify(client, &channel_id, thread_root.as_deref());
                        }
                    }
                    RuntimeCommand::SendMessage {
                        creds,
                        channel_id,
                        channel_type,
                        content,
                        mention_pubkeys,
                        files,
                        reply_to,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let result = match build_client(&creds) {
                                Ok(client) => {
                                    let surface =
                                        ChannelMessageSurface::from_channel_type(&channel_type);
                                    if files.is_empty() {
                                        client
                                            .send_channel_message(
                                                &channel_id,
                                                surface,
                                                &content,
                                                &mention_pubkeys,
                                                reply_to.as_deref(),
                                            )
                                            .await
                                            .map_err(|error| error.to_string())
                                    } else {
                                        client
                                            .send_channel_message_with_files(
                                                &channel_id,
                                                surface,
                                                &content,
                                                &mention_pubkeys,
                                                reply_to.as_deref(),
                                                &files,
                                            )
                                            .await
                                            .map(|_| ())
                                            .map_err(|error| error.to_string())
                                    }
                                }
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::MessageSent {
                                    channel_id,
                                    reply_to,
                                    result,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::EditMessage {
                        creds,
                        channel_id,
                        event_id,
                        content,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let result = match build_client(&creds) {
                                Ok(client) => client
                                    .edit_message(&event_id, &content)
                                    .await
                                    .map_err(|error| error.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::MessageEdited {
                                    channel_id,
                                    event_id,
                                    content,
                                    result,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::VoteMessage {
                        creds,
                        event_id,
                        direction,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.vote_message(&event_id, direction).await
                                {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(format!(
                                                "Recorded {direction}vote"
                                            )))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Vote failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::DeleteMessage {
                        creds,
                        channel_id,
                        event_id,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let result = match build_client(&creds) {
                                Ok(client) => client
                                    .delete_message(&event_id)
                                    .await
                                    .map_err(|error| error.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::MessageDeleted {
                                    channel_id,
                                    event_id,
                                    result,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::ToggleReaction {
                        creds,
                        event_id,
                        emoji,
                        remove,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(client) => client,
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                    return;
                                }
                            };
                            let write_res = if remove {
                                client.remove_reaction(&event_id, &emoji).await
                            } else {
                                client.add_reaction(&event_id, &emoji, None).await
                            };
                            if let Err(error) = write_res {
                                let _ = tx
                                    .send(RuntimeEvent::Error(format!(
                                        "Reaction failed: {error}"
                                    )))
                                    .await;
                                return;
                            }
                            let reactions = client
                                .query_reactions(&event_id)
                                .await
                                .map_err(|error| error.to_string());
                            let _ = tx
                                .send(RuntimeEvent::ReactionsLoaded {
                                    event_id,
                                    reactions,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::LoadReactions { creds, event_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let reactions = match build_client(&creds) {
                                Ok(client) => client
                                    .query_reactions(&event_id)
                                    .await
                                    .map_err(|error| error.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::ReactionsLoaded {
                                    event_id,
                                    reactions,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::LoadOlderMessages {
                        creds,
                        channel_id,
                        cursor,
                        before_created_at,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(client) => client,
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::OlderMessagesLoaded {
                                            channel_id,
                                            messages: Err(error),
                                            window: None,
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                    return;
                                }
                            };
                            if let Some(window_cursor) = cursor {
                                match client
                                    .channel_window(
                                        &channel_id,
                                        CHANNEL_WINDOW_PAGE_LIMIT,
                                        Some(&window_cursor),
                                    )
                                    .await
                                {
                                    Ok(page) if page.valid => {
                                        let profiles =
                                            hydrate_message_profiles(&client, &page.messages).await;
                                        let meta = ChannelWindowMeta {
                                            active: true,
                                            summaries: page.summaries,
                                            has_more: page.has_more,
                                            next_cursor: page.next_cursor,
                                        };
                                        let _ = tx
                                            .send(RuntimeEvent::OlderMessagesLoaded {
                                                channel_id,
                                                messages: Ok(page.messages),
                                                window: Some(meta),
                                                profiles,
                                            })
                                            .await;
                                        return;
                                    }
                                    Ok(_) | Err(_) => {}
                                }
                            }
                            let filter = TuiRelayClient::channel_history_page_filter(
                                &channel_id,
                                CHANNEL_WINDOW_PAGE_LIMIT,
                                before_created_at,
                            );
                            match client.query_messages(&[filter]).await {
                                Ok(views) => {
                                    let messages: Vec<Message> =
                                        views.into_iter().map(Message::from).collect();
                                    let profiles =
                                        hydrate_message_profiles(&client, &messages).await;
                                    let _ = tx
                                        .send(RuntimeEvent::OlderMessagesLoaded {
                                            channel_id,
                                            messages: Ok(messages),
                                            window: None,
                                            profiles,
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::OlderMessagesLoaded {
                                            channel_id,
                                            messages: Err(error.to_string()),
                                            window: None,
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadThread {
                        creds,
                        channel_id,
                        root_id,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(client) => client,
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::ThreadLoaded {
                                            channel_id,
                                            root_id,
                                            messages: Err(error),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                    return;
                                }
                            };
                            let filter = TuiRelayClient::thread_filter(&channel_id, &root_id, 200);
                            match client.query_messages(&[filter]).await {
                                Ok(views) => {
                                    let messages: Vec<Message> =
                                        views.into_iter().map(Message::from).collect();
                                    let profiles =
                                        hydrate_message_profiles(&client, &messages).await;
                                    let _ = tx
                                        .send(RuntimeEvent::ThreadLoaded {
                                            channel_id,
                                            root_id,
                                            messages: Ok(messages),
                                            profiles,
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::ThreadLoaded {
                                            channel_id,
                                            root_id,
                                            messages: Err(error.to_string()),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::CreateChannel { creds, options } => {
                        let tx = event_tx.clone();
                        let name = options.name.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.create_channel(&options).await {
                                    Ok(value) => {
                                        let channel_id = value
                                            .get("channel_id")
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string);
                                        let _ = tx
                                            .send(RuntimeEvent::ChannelCreated {
                                                name,
                                                channel_id,
                                                error: None,
                                            })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::ChannelCreated {
                                                name,
                                                channel_id: None,
                                                error: Some(error.to_string()),
                                            })
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::ChannelCreated {
                                            name,
                                            channel_id: None,
                                            error: Some(error),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::OpenDm { creds, pubkey } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.open_dm(&pubkey).await {
                                    Ok(value) => {
                                        let channel_id = value
                                            .get("channel_id")
                                            .or_else(|| value.get("id"))
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string);
                                        let _ = tx
                                            .send(RuntimeEvent::DmOpened {
                                                channel_id,
                                                error: None,
                                            })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::DmOpened {
                                                channel_id: None,
                                                error: Some(error.to_string()),
                                            })
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::DmOpened {
                                            channel_id: None,
                                            error: Some(error),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::JoinChannel { creds, channel_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.join_channel(&channel_id).await {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(
                                                "Joined channel".to_string(),
                                            ))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Join channel failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::SetChannelPreference {
                        creds,
                        kind,
                        channel_id,
                        enabled,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            if let Ok(client) = build_client(&creds) {
                                let store_kind = match kind {
                                    ChannelPreferenceKind::Stars => {
                                        ChannelPreferenceStoreKind::Stars
                                    }
                                    ChannelPreferenceKind::Mutes => {
                                        ChannelPreferenceStoreKind::Mutes
                                    }
                                };
                                if let Err(error) = client
                                    .set_channel_preference(store_kind, &channel_id, enabled)
                                    .await
                                {
                                    let _ = tx
                                        .send(RuntimeEvent::Error(format!(
                                            "Preference update failed: {error}"
                                        )))
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::SearchMessages { creds, query } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(client) => client,
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::SearchResults {
                                            query,
                                            messages: Err(error),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                    return;
                                }
                            };
                            let filter = TuiRelayClient::search_filter(&query, 50);
                            match client.query_messages(&[filter]).await {
                                Ok(views) => {
                                    let messages: Vec<Message> =
                                        views.into_iter().map(Message::from).collect();
                                    let profiles =
                                        hydrate_message_profiles(&client, &messages).await;
                                    let _ = tx
                                        .send(RuntimeEvent::SearchResults {
                                            query,
                                            messages: Ok(messages),
                                            profiles,
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::SearchResults {
                                            query,
                                            messages: Err(error.to_string()),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::SetPresence { creds, status } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            if let Ok(client) = build_client(&creds) {
                                if let Err(error) = client.set_presence(status).await {
                                    let _ = tx
                                        .send(RuntimeEvent::Error(format!(
                                            "Presence update failed: {error}"
                                        )))
                                        .await;
                                } else {
                                    let _ = tx
                                        .send(RuntimeEvent::Notice(format!(
                                            "Presence set to {}",
                                            status.as_str()
                                        )))
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadFeed { creds, feed_type } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(c) => c,
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::FeedLoaded {
                                            messages: Err(error),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                    return;
                                }
                            };
                            let filter =
                                TuiRelayClient::feed_filter(client.public_key(), feed_type, 80);
                            match client.query_messages(&[filter]).await {
                                Ok(views) => {
                                    let messages: Vec<Message> =
                                        views.into_iter().map(Message::from).collect();
                                    let profiles =
                                        hydrate_message_profiles(&client, &messages).await;
                                    let _ = tx
                                        .send(RuntimeEvent::FeedLoaded {
                                            messages: Ok(messages),
                                            profiles,
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::FeedLoaded {
                                            messages: Err(error.to_string()),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadPulse { creds, mine_only } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let client = match build_client(&creds) {
                                Ok(c) => c,
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::PulseLoaded {
                                            messages: Err(error),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                    return;
                                }
                            };
                            let own_pk = client.public_key_hex();
                            let result = if mine_only {
                                client
                                    .social_user_notes(&own_pk, 60)
                                    .await
                                    .map_err(|e| e.to_string())
                            } else {
                                let contacts = client.contact_list(&own_pk).await.unwrap_or_default();
                                let mut authors: Vec<String> = contacts
                                    .into_iter()
                                    .map(|c| c.pubkey)
                                    .filter(|pk| !pk.is_empty())
                                    .collect();
                                authors.push(own_pk);
                                authors.sort();
                                authors.dedup();
                                let filter = serde_json::json!({
                                    "kinds": [buzz_core::kind::KIND_TEXT_NOTE],
                                    "authors": authors,
                                    "limit": 80,
                                });
                                client
                                    .query_messages(&[filter])
                                    .await
                                    .map(|views| views.into_iter().map(Message::from).collect())
                                    .map_err(|e| e.to_string())
                            };
                            match result {
                                Ok(mut messages) => {
                                    messages.sort_by_key(|a| std::cmp::Reverse(a.created_at));
                                    let profiles =
                                        hydrate_message_profiles(&client, &messages).await;
                                    let _ = tx
                                        .send(RuntimeEvent::PulseLoaded {
                                            messages: Ok(messages),
                                            profiles,
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::PulseLoaded {
                                            messages: Err(error),
                                            profiles: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::PublishPulseNote { creds, content } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.publish_social_note(&content, None).await
                                {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(
                                                "Published Pulse note".to_string(),
                                            ))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Pulse publish failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadCanvas { creds, channel_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let canvas = match build_client(&creds) {
                                Ok(client) => client
                                    .get_canvas(&channel_id)
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::CanvasLoaded { channel_id, canvas })
                                .await;
                        });
                    }
                    RuntimeCommand::SaveCanvas {
                        creds,
                        channel_id,
                        content,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.set_canvas(&channel_id, &content).await
                                {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::CanvasLoaded {
                                                channel_id: channel_id.clone(),
                                                canvas: Ok(CanvasDocument {
                                                    channel_id,
                                                    content: Some(content),
                                                }),
                                            })
                                            .await;
                                        let _ = tx
                                            .send(RuntimeEvent::Notice("Canvas saved".to_string()))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Save canvas failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadWorkflows { creds, channel_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let workflows = match build_client(&creds) {
                                Ok(client) => client
                                    .list_workflows(&channel_id)
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::WorkflowsLoaded {
                                    channel_id,
                                    workflows,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::LoadWorkflowRuns { creds, workflow_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let runs = match build_client(&creds) {
                                Ok(client) => client
                                    .get_workflow_runs(&workflow_id)
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::WorkflowRunsLoaded { workflow_id, runs })
                                .await;
                        });
                    }
                    RuntimeCommand::TriggerWorkflow { creds, workflow_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.trigger_workflow(&workflow_id, None).await
                                {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(
                                                "Workflow triggered".to_string(),
                                            ))
                                            .await;
                                        let runs = client
                                            .get_workflow_runs(&workflow_id)
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx
                                            .send(RuntimeEvent::WorkflowRunsLoaded {
                                                workflow_id,
                                                runs,
                                            })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Trigger failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadRepos { creds } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let repos = match build_client(&creds) {
                                Ok(client) => client.list_repos().await.map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx.send(RuntimeEvent::ReposLoaded { repos }).await;
                        });
                    }
                    RuntimeCommand::LoadRepoDetails {
                        creds,
                        repo_owner,
                        repo_id,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => {
                                    let (issues, prs, patches) = tokio::join!(
                                        client.list_repo_issues(&repo_owner, &repo_id, 50),
                                        client.list_repo_pull_requests(&repo_owner, &repo_id, 50),
                                        client.list_repo_patches(&repo_owner, &repo_id, 50),
                                    );
                                    let _ = tx
                                        .send(RuntimeEvent::RepoDetailsLoaded {
                                            repo_id,
                                            issues: issues.map_err(|e| e.to_string()),
                                            prs: prs.map_err(|e| e.to_string()),
                                            patches: patches.map_err(|e| e.to_string()),
                                        })
                                        .await;
                                }
                                Err(error) => {
                                    let _ = tx
                                        .send(RuntimeEvent::RepoDetailsLoaded {
                                            repo_id,
                                            issues: Err(error.clone()),
                                            prs: Err(error.clone()),
                                            patches: Err(error),
                                        })
                                        .await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadNotes { creds, mine_only } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let notes = match build_client(&creds) {
                                Ok(client) => client
                                    .list_notes_with(&ListNotesOptions {
                                        author: if mine_only {
                                            NoteAuthor::Me
                                        } else {
                                            NoteAuthor::All
                                        },
                                        tag: None,
                                        limit: 60,
                                    })
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx.send(RuntimeEvent::NotesLoaded { notes }).await;
                        });
                    }
                    RuntimeCommand::SaveNote { creds, options } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.set_note(&options).await {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice("Note saved".to_string()))
                                            .await;
                                        let notes = client
                                            .list_notes_with(&ListNotesOptions {
                                                author: NoteAuthor::Me,
                                                tag: None,
                                                limit: 60,
                                            })
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx.send(RuntimeEvent::NotesLoaded { notes }).await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Save note failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::DeleteNote { creds, slug } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.delete_note(&slug).await {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(format!(
                                                "Deleted note '{slug}'"
                                            )))
                                            .await;
                                        let notes = client
                                            .list_notes_with(&ListNotesOptions {
                                                author: NoteAuthor::Me,
                                                tag: None,
                                                limit: 60,
                                            })
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx.send(RuntimeEvent::NotesLoaded { notes }).await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Delete note failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadReminders { creds } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let reminders = match build_client(&creds) {
                                Ok(client) => {
                                    client.fetch_reminders().await.map_err(|e| e.to_string())
                                }
                                Err(error) => Err(error),
                            };
                            let _ = tx.send(RuntimeEvent::RemindersLoaded { reminders }).await;
                        });
                    }
                    RuntimeCommand::CreateReminder {
                        creds,
                        note,
                        not_before,
                        target,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => {
                                    match client
                                        .create_reminder(target, not_before, Some(note))
                                        .await
                                    {
                                        Ok(_) => {
                                            let _ = tx
                                                .send(RuntimeEvent::Notice(
                                                    "Reminder created".to_string(),
                                                ))
                                                .await;
                                            let reminders = client
                                                .fetch_reminders()
                                                .await
                                                .map_err(|e| e.to_string());
                                            let _ = tx
                                                .send(RuntimeEvent::RemindersLoaded { reminders })
                                                .await;
                                        }
                                        Err(error) => {
                                            let _ = tx
                                                .send(RuntimeEvent::Error(format!(
                                                    "Create reminder failed: {error}"
                                                )))
                                                .await;
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::CompleteReminder { creds, reminder } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.complete_reminder(&reminder).await {
                                    Ok(_) => {
                                        let reminders = client
                                            .fetch_reminders()
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx
                                            .send(RuntimeEvent::RemindersLoaded { reminders })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Complete reminder failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::CancelReminder { creds, reminder } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.cancel_reminder(&reminder).await {
                                    Ok(_) => {
                                        let reminders = client
                                            .fetch_reminders()
                                            .await
                                            .map_err(|e| e.to_string());
                                        let _ = tx
                                            .send(RuntimeEvent::RemindersLoaded { reminders })
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Cancel reminder failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadProfileView { creds } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            if let Ok(client) = build_client(&creds) {
                                let pk = client.public_key_hex();
                                let (profile, status, contacts, reports, metrics) = tokio::join!(
                                    client.current_profile(),
                                    client.user_status(&pk),
                                    client.contact_list(&pk),
                                    client.moderation_reports(),
                                    client.agent_turn_metrics(30),
                                );
                                let _ = tx
                                    .send(RuntimeEvent::ProfileViewLoaded {
                                        profile: profile.ok().flatten(),
                                        status: status.ok().flatten(),
                                        contacts: contacts.unwrap_or_default(),
                                        reports: reports.unwrap_or_default(),
                                        metrics: metrics.unwrap_or_default(),
                                    })
                                    .await;
                            }
                        });
                    }
                    RuntimeCommand::UpdateProfileField {
                        creds,
                        field,
                        value,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.set_profile_field(field, &value).await {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(
                                                "Profile updated".to_string(),
                                            ))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Profile update failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::UpdateUserStatus { creds, emoji, text } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => match client.set_user_status(&text, &emoji).await {
                                    Ok(_) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Notice(
                                                "Status updated".to_string(),
                                            ))
                                            .await;
                                    }
                                    Err(error) => {
                                        let _ = tx
                                            .send(RuntimeEvent::Error(format!(
                                                "Status update failed: {error}"
                                            )))
                                            .await;
                                    }
                                },
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::DismissModerationReport { creds, report_id } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            match build_client(&creds) {
                                Ok(client) => {
                                    match client.dismiss_moderation_report(&report_id).await {
                                        Ok(_) => {
                                            let _ = tx
                                                .send(RuntimeEvent::Notice(
                                                    "Report dismissed".to_string(),
                                                ))
                                                .await;
                                        }
                                        Err(error) => {
                                            let _ = tx
                                                .send(RuntimeEvent::Error(format!(
                                                    "Dismiss failed: {error}"
                                                )))
                                                .await;
                                        }
                                    }
                                }
                                Err(error) => {
                                    let _ = tx.send(RuntimeEvent::Error(error)).await;
                                }
                            }
                        });
                    }
                    RuntimeCommand::LoadAgentMemory {
                        creds,
                        agent_pubkey,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let entries = match build_client(&creds) {
                                Ok(client) => client
                                    .list_memory(&agent_pubkey)
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::AgentMemoryLoaded {
                                    agent_pubkey,
                                    entries,
                                })
                                .await;
                        });
                    }
                    RuntimeCommand::LoadAgentMemoryBody {
                        creds,
                        agent_pubkey,
                        slug,
                    } => {
                        let tx = event_tx.clone();
                        tokio::spawn(async move {
                            let body = match build_client(&creds) {
                                Ok(client) => client
                                    .get_memory(&agent_pubkey, &slug)
                                    .await
                                    .map_err(|e| e.to_string()),
                                Err(error) => Err(error),
                            };
                            let _ = tx
                                .send(RuntimeEvent::AgentMemoryBodyLoaded {
                                    agent_pubkey,
                                    slug,
                                    body,
                                })
                                .await;
                        });
                    }
                }
            }
            Some(update) = live_rx.recv() => {
                if live_runtime.is_current(&update) {
                    let _ = event_tx.send(RuntimeEvent::Live(update.event)).await;
                }
            }
            Some(event) = refresh_rx.recv() => {
                let current = match &event {
                    RefreshEvent::Primary { generation, .. } => {
                        refresh_runtime.is_current_primary(*generation)
                    }
                    RefreshEvent::Hydrate { generation, .. } => {
                        refresh_runtime.is_current_hydrate(*generation)
                    }
                };
                if current {
                    let _ = event_tx.send(RuntimeEvent::Refresh(event)).await;
                }
            }
            Some(event) = agent_rx.recv() => {
                if agent_runtime.is_current(event.generation) {
                    let _ = event_tx.send(RuntimeEvent::Agents(event)).await;
                }
            }
            Some(event) = read_state_rx.recv() => {
                read_state_runtime.complete();
                let _ = event_tx.send(RuntimeEvent::ReadState(event)).await;
            }
            _ = async {
                if let Some(interval) = safety_interval.as_mut() {
                    interval.tick().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                let _ = event_tx.send(RuntimeEvent::SafetyTick).await;
            }
        }
    }
}
