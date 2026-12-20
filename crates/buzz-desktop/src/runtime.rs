use std::collections::BTreeSet;
use std::time::Duration;

use buzz_app_core::client::app_data::ChannelPreferenceStoreKind;
use buzz_app_core::client::{
    timeline_profile_pubkeys, ChannelMessageSurface, ChannelPreferenceKind, CreateChannelOptions,
    Message, PresenceStatus, Reaction, TuiRelayClient, UserProfile, WindowCursor,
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
