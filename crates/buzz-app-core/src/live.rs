use std::time::{Duration, Instant};

use buzz_client::RelayMessage;
use buzz_core::kind::{
    KIND_CONTACT_LIST, KIND_DELETION, KIND_EMOJI_SET, KIND_MEMBER_ADDED_NOTIFICATION,
    KIND_MEMBER_REMOVED_NOTIFICATION, KIND_NIP29_DELETE_EVENT, KIND_NIP29_GROUP_MEMBERS,
    KIND_NIP29_GROUP_METADATA, KIND_PRESENCE_SNAPSHOT, KIND_PRESENCE_UPDATE, KIND_REACTION,
    KIND_READ_STATE, KIND_STREAM_MESSAGE_EDIT, KIND_TEXT_NOTE, KIND_TYPING_INDICATOR,
};
use nostr::{Filter, PublicKey};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::client::{RelayClientError, TuiMessageView, TuiRelayClient};

const ACTIVE_CHANNEL_SUBSCRIPTION_ID: &str = "buzz-tui-active-channel";
const WORKSPACE_SUBSCRIPTION_ID: &str = "buzz-tui-workspace";
const LIVE_RECV_TIMEOUT: Duration = Duration::from_secs(30);
const LIVE_RECONNECT_MAX_DELAY_SECS: u64 = 30;

/// Fast first retry, then exponential escalation capped at 30s — mirrors the
/// desktop's fast-path/escalation reconnect behavior.
fn reconnect_delay(attempt: u32) -> Duration {
    let secs = match attempt {
        0 | 1 => 1,
        attempt => (1u64 << (attempt - 1).min(6)).min(LIVE_RECONNECT_MAX_DELAY_SECS),
    };
    Duration::from_secs(secs)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveChannelTarget {
    pub relay_url: String,
    pub channel_id: String,
    pub presence_pubkeys: Vec<String>,
    pub since: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveWorkspaceTarget {
    pub relay_url: String,
    pub presence_pubkeys: Vec<String>,
    pub since: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiveEvent {
    Message(TuiMessageView),
    Edit {
        target_id: String,
        pubkey: String,
        content: String,
        created_at: u64,
        event_id: String,
    },
    Delete {
        pubkey: String,
        moderator: bool,
        target_ids: Vec<String>,
    },
    Typing {
        pubkey: String,
        thread_root: Option<String>,
    },
    ReactionsChanged {
        target_ids: Vec<String>,
    },
    /// The relay signed a notice that we joined or left a channel.
    MembershipNotice {
        added: bool,
        channel_id: String,
    },
    WorkspaceChanged,
    Notice(String),
    Error(String),
}

/// Generation-tagged delivery prevents queued events from a previous channel or
/// identity from changing the current view after its subscription is aborted.
#[derive(Debug)]
pub struct LiveUpdate {
    stream: &'static str,
    generation: u64,
    pub event: LiveEvent,
}

struct LiveSender {
    tx: UnboundedSender<LiveUpdate>,
    stream: &'static str,
    generation: u64,
}

impl LiveSender {
    fn send(&self, event: LiveEvent) {
        let _ = self.tx.send(LiveUpdate {
            stream: self.stream,
            generation: self.generation,
            event,
        });
    }
}

/// Best-effort typing writes are bounded and never block terminal input.
#[derive(Default)]
pub struct TypingRuntime {
    last_sent: Option<(String, Instant)>,
    task: Option<JoinHandle<()>>,
}

impl TypingRuntime {
    pub fn notify(&mut self, client: TuiRelayClient, channel_id: &str, thread_root: Option<&str>) {
        let scope = format!(
            "{}:{}:{channel_id}:{}",
            client.relay_url(),
            client.public_key_hex(),
            thread_root.unwrap_or_default()
        );
        if self
            .last_sent
            .as_ref()
            .is_some_and(|(last, time)| *last == scope && time.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let Ok(event) = client.build_typing_event(channel_id, thread_root) else {
            return;
        };
        self.last_sent = Some((scope, Instant::now()));
        self.task = Some(tokio::spawn(async move {
            let _ = client.submit_event(&event).await;
        }));
    }
}

impl Drop for TypingRuntime {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub struct LiveRuntime {
    channel_generation: u64,
    workspace_generation: u64,
    private_key: Option<String>,
    auth_tag: Option<String>,
    channel_target: Option<LiveChannelTarget>,
    channel_task: Option<JoinHandle<()>>,
    workspace_target: Option<LiveWorkspaceTarget>,
    workspace_task: Option<JoinHandle<()>>,
    tx: UnboundedSender<LiveUpdate>,
}

impl LiveRuntime {
    pub fn new(
        private_key: Option<String>,
        auth_tag: Option<String>,
        tx: UnboundedSender<LiveUpdate>,
    ) -> Self {
        Self {
            channel_generation: 0,
            workspace_generation: 0,
            private_key,
            auth_tag,
            channel_target: None,
            channel_task: None,
            workspace_target: None,
            workspace_task: None,
            tx,
        }
    }

    pub fn sync_active_channel(&mut self, target: Option<LiveChannelTarget>) {
        if same_live_stream(self.channel_target.as_ref(), target.as_ref()) {
            return;
        }

        if let Some(task) = self.channel_task.take() {
            task.abort();
        }
        self.channel_generation += 1;
        self.channel_target = target.clone();
        let tx = self.sender(ACTIVE_CHANNEL_SUBSCRIPTION_ID);

        let Some(target) = target else {
            return;
        };
        let Some(private_key) = self.private_key.clone() else {
            return;
        };
        let channel_id = match Uuid::parse_str(&target.channel_id) {
            Ok(channel_id) => channel_id,
            Err(error) => {
                tx.send(LiveEvent::Error(format!(
                    "live channel subscription skipped: invalid channel id: {error}"
                )));
                return;
            }
        };
        let client =
            match TuiRelayClient::new(&target.relay_url, &private_key, self.auth_tag.clone()) {
                Ok(client) => client,
                Err(error) => {
                    tx.send(LiveEvent::Error(format!(
                        "live relay setup failed: {error}"
                    )));
                    return;
                }
            };
        self.channel_task = Some(tokio::spawn(async move {
            run_live_subscription(
                client,
                ACTIVE_CHANNEL_SUBSCRIPTION_ID,
                target.since,
                tx,
                move |_client, since_cursor| channel_live_filters(channel_id, since_cursor),
            )
            .await;
        }));
    }

    pub fn sync_workspace(&mut self, target: Option<LiveWorkspaceTarget>) {
        if same_workspace_stream(self.workspace_target.as_ref(), target.as_ref()) {
            return;
        }
        if let Some(task) = self.workspace_task.take() {
            task.abort();
        }
        self.workspace_generation += 1;
        self.workspace_target = target.clone();
        let tx = self.sender(WORKSPACE_SUBSCRIPTION_ID);
        let (Some(target), Some(private_key)) = (target, self.private_key.clone()) else {
            return;
        };
        let client =
            match TuiRelayClient::new(&target.relay_url, &private_key, self.auth_tag.clone()) {
                Ok(client) => client,
                Err(error) => {
                    tx.send(LiveEvent::Error(format!(
                        "workspace live relay setup failed: {error}"
                    )));
                    return;
                }
            };
        self.workspace_task = Some(tokio::spawn(async move {
            let presence_pubkeys = target.presence_pubkeys;
            run_live_subscription(
                client,
                WORKSPACE_SUBSCRIPTION_ID,
                target.since,
                tx,
                move |client, since_cursor| {
                    workspace_invalidation_filters(client, &presence_pubkeys, since_cursor)
                },
            )
            .await;
        }));
    }

    pub fn update_credentials(&mut self, private_key: Option<String>, auth_tag: Option<String>) {
        if self.private_key == private_key && self.auth_tag == auth_tag {
            return;
        }
        self.stop();
        self.channel_target = None;
        self.workspace_target = None;
        self.private_key = private_key;
        self.auth_tag = auth_tag;
    }

    fn sender(&self, stream: &'static str) -> LiveSender {
        LiveSender {
            tx: self.tx.clone(),
            stream,
            generation: self.generation(stream),
        }
    }

    fn generation(&self, stream: &str) -> u64 {
        if stream == ACTIVE_CHANNEL_SUBSCRIPTION_ID {
            self.channel_generation
        } else {
            self.workspace_generation
        }
    }

    pub fn is_current(&self, update: &LiveUpdate) -> bool {
        self.generation(update.stream) == update.generation
    }

    pub fn stop(&mut self) {
        self.channel_generation += 1;
        self.workspace_generation += 1;
        self.channel_target = None;
        self.workspace_target = None;
        if let Some(task) = self.channel_task.take() {
            task.abort();
        }
        if let Some(task) = self.workspace_task.take() {
            task.abort();
        }
    }
}

impl Drop for LiveRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn run_live_subscription<F>(
    client: TuiRelayClient,
    subscription_id: &'static str,
    since: Option<u64>,
    tx: LiveSender,
    mut filters_for_since: F,
) where
    F: FnMut(&TuiRelayClient, Option<u64>) -> Vec<Filter>,
{
    let mut since_cursor = since;
    let mut attempt: u32 = 0;
    loop {
        let filters = filters_for_since(&client, since_cursor);
        let mut subscription = match client.subscribe_live(subscription_id, filters).await {
            Ok(subscription) => {
                if attempt > 0 {
                    tx.send(LiveEvent::Notice(format!("{subscription_id} reconnected")));
                }
                attempt = 0;
                subscription
            }
            Err(error) => {
                attempt = attempt.saturating_add(1);
                let delay = reconnect_delay(attempt);
                tx.send(LiveEvent::Error(format!(
                    "{subscription_id} subscription failed: {error}; retrying in {}s",
                    delay.as_secs()
                )));
                tokio::time::sleep(delay).await;
                continue;
            }
        };

        loop {
            match subscription.next_event(LIVE_RECV_TIMEOUT).await {
                Ok(RelayMessage::Event { event, .. }) => {
                    advance_since_cursor(&mut since_cursor, event.created_at.as_secs());
                    if let Some(event) = live_event_for_relay_event(&event) {
                        tx.send(event);
                    }
                }
                Ok(RelayMessage::Notice { message }) => {
                    tx.send(LiveEvent::Notice(message));
                }
                Ok(RelayMessage::Closed { message, .. }) => {
                    tx.send(LiveEvent::Error(format!(
                        "{subscription_id} subscription closed: {message}; reconnecting"
                    )));
                    break;
                }
                Ok(_) => {}
                Err(RelayClientError::Timeout) => {}
                Err(error) => {
                    tx.send(LiveEvent::Error(format!(
                        "{subscription_id} subscription failed: {error}; reconnecting"
                    )));
                    break;
                }
            }
        }

        let _ = subscription.close(subscription_id).await;
        attempt = attempt.saturating_add(1);
        tokio::time::sleep(reconnect_delay(attempt)).await;
    }
}

fn is_timeline_message_kind(kind: u16) -> bool {
    crate::client::is_timeline_message_kind(u64::from(kind))
}

fn channel_live_filters(channel_id: Uuid, since: Option<u64>) -> Vec<Filter> {
    vec![
        TuiRelayClient::channel_messages_filter(channel_id, since),
        TuiRelayClient::channel_typing_filter(channel_id, since),
    ]
}

fn workspace_invalidation_filters(
    client: &TuiRelayClient,
    presence_pubkeys: &[String],
    since: Option<u64>,
) -> Vec<Filter> {
    let public_key = client.public_key();
    let presence_pubkeys = presence_public_keys(public_key, presence_pubkeys);
    vec![
        TuiRelayClient::joined_channels_filter(public_key, since),
        TuiRelayClient::membership_notices_filter(public_key, since),
        TuiRelayClient::mentions_filter(public_key, since),
        TuiRelayClient::app_data_filter(public_key, since),
        TuiRelayClient::contacts_filter(public_key, since),
        TuiRelayClient::presence_filter(presence_pubkeys, since),
        TuiRelayClient::channel_metadata_filter(since),
        TuiRelayClient::custom_emoji_filter(since),
        // Standard reactions and their NIP-09 removals carry e-tags, not h-tags.
        Filter::new()
            .kinds([nostr::Kind::Reaction, nostr::Kind::EventDeletion])
            .since(nostr::Timestamp::from(
                since.unwrap_or_else(|| nostr::Timestamp::now().as_secs()),
            )),
    ]
}

fn presence_public_keys(own_pubkey: PublicKey, pubkeys: &[String]) -> Vec<PublicKey> {
    let mut parsed = pubkeys
        .iter()
        .filter_map(|pubkey| PublicKey::from_hex(pubkey).ok())
        .collect::<Vec<_>>();
    if !parsed.iter().any(|pubkey| pubkey == &own_pubkey) {
        parsed.push(own_pubkey);
    }
    parsed.sort_by_key(PublicKey::to_hex);
    parsed.dedup();
    parsed
}

fn live_event_for_relay_event(event: &nostr::Event) -> Option<LiveEvent> {
    let kind = event.kind.as_u16();
    if is_timeline_message_kind(kind) {
        return Some(LiveEvent::Message(TuiRelayClient::normalize_message_event(
            event,
        )));
    }
    if u32::from(kind) == KIND_STREAM_MESSAGE_EDIT {
        let target_id = event.tags.iter().find_map(|tag| {
            let parts = tag.as_slice();
            (parts.first().map(String::as_str) == Some("e"))
                .then(|| parts.get(1).cloned())
                .flatten()
        })?;
        return Some(LiveEvent::Edit {
            target_id,
            pubkey: event.pubkey.to_hex(),
            content: event.content.clone(),
            created_at: event.created_at.as_secs(),
            event_id: event.id.to_hex(),
        });
    }
    if matches!(u32::from(kind), KIND_DELETION | KIND_NIP29_DELETE_EVENT) {
        let target_ids = event
            .tags
            .iter()
            .filter_map(|tag| {
                let parts = tag.as_slice();
                (parts.first().map(String::as_str) == Some("e"))
                    .then(|| parts.get(1).cloned())
                    .flatten()
            })
            .collect::<Vec<_>>();
        if !target_ids.is_empty() {
            return Some(LiveEvent::Delete {
                pubkey: event.pubkey.to_hex(),
                moderator: u32::from(kind) == KIND_NIP29_DELETE_EVENT,
                target_ids,
            });
        }
    }
    if u32::from(kind) == KIND_REACTION {
        let target_ids = event
            .tags
            .iter()
            .filter_map(|tag| {
                let parts = tag.as_slice();
                (parts.first().map(String::as_str) == Some("e"))
                    .then(|| parts.get(1).cloned())
                    .flatten()
            })
            .collect();
        return Some(LiveEvent::ReactionsChanged { target_ids });
    }
    if u32::from(kind) == KIND_TYPING_INDICATOR {
        return Some(LiveEvent::Typing {
            thread_root: buzz_core::nip10::parse_thread_markers(&event.tags)
                .resolve()
                .map(|(root, _)| root),
            pubkey: event.pubkey.to_hex(),
        });
    }
    if matches!(
        u32::from(kind),
        KIND_MEMBER_ADDED_NOTIFICATION | KIND_MEMBER_REMOVED_NOTIFICATION
    ) {
        let channel_id = event.tags.iter().find_map(|tag| {
            let parts = tag.as_slice();
            (parts.first().map(String::as_str) == Some("h"))
                .then(|| parts.get(1).cloned())
                .flatten()
        });
        if let Some(channel_id) = channel_id {
            return Some(LiveEvent::MembershipNotice {
                added: u32::from(kind) == KIND_MEMBER_ADDED_NOTIFICATION,
                channel_id,
            });
        }
        // No channel tag: fall through to a plain workspace refresh.
    }
    workspace_invalidation_kind(kind).then_some(LiveEvent::WorkspaceChanged)
}

fn workspace_invalidation_kind(kind: u16) -> bool {
    matches!(
        u32::from(kind),
        KIND_MEMBER_ADDED_NOTIFICATION
            | KIND_MEMBER_REMOVED_NOTIFICATION
            | KIND_NIP29_GROUP_MEMBERS
            | KIND_TEXT_NOTE
            | KIND_READ_STATE
            | KIND_CONTACT_LIST
            | KIND_PRESENCE_UPDATE
            | KIND_PRESENCE_SNAPSHOT
            | KIND_NIP29_GROUP_METADATA
            | KIND_EMOJI_SET
    )
}

fn advance_since_cursor(cursor: &mut Option<u64>, created_at: u64) {
    // A future-dated event must not suppress ordinary messages after reconnect.
    let created_at = created_at.min(nostr::Timestamp::now().as_secs());
    if cursor.is_none_or(|current| created_at > current) {
        *cursor = Some(created_at);
    }
}

fn same_live_stream(left: Option<&LiveChannelTarget>, right: Option<&LiveChannelTarget>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => {
            left.relay_url == right.relay_url
                && left.channel_id == right.channel_id
                && left.presence_pubkeys == right.presence_pubkeys
        }
        (None, None) => true,
        _ => false,
    }
}

fn same_workspace_stream(
    left: Option<&LiveWorkspaceTarget>,
    right: Option<&LiveWorkspaceTarget>,
) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => {
            left.relay_url == right.relay_url && left.presence_pubkeys == right.presence_pubkeys
        }
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buzz_core::kind::{
        KIND_FORUM_COMMENT, KIND_FORUM_POST, KIND_HUDDLE_STARTED, KIND_STREAM_MESSAGE,
        KIND_STREAM_MESSAGE_V2, KIND_SYSTEM_MESSAGE,
    };
    use nostr::{EventBuilder, Keys, Kind, Tag};
    use tokio::sync::mpsc;

    #[test]
    fn future_dated_events_cannot_poison_the_reconnect_cursor() {
        let mut cursor = None;
        advance_since_cursor(&mut cursor, u64::MAX);
        assert!(cursor.unwrap() <= nostr::Timestamp::now().as_secs());
    }

    #[test]
    fn aborted_streams_cannot_apply_already_queued_events() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut runtime = LiveRuntime::new(None, None, tx);
        runtime
            .sender(ACTIVE_CHANNEL_SUBSCRIPTION_ID)
            .send(LiveEvent::WorkspaceChanged);
        let stale = rx.try_recv().unwrap();
        assert!(runtime.is_current(&stale));
        runtime.sync_active_channel(Some(LiveChannelTarget {
            relay_url: "http://localhost:3000".into(),
            channel_id: Uuid::new_v4().to_string(),
            presence_pubkeys: vec![],
            since: None,
        }));
        assert!(!runtime.is_current(&stale));
        runtime
            .sender(WORKSPACE_SUBSCRIPTION_ID)
            .send(LiveEvent::WorkspaceChanged);
        let update = rx.try_recv().unwrap();
        assert!(runtime.is_current(&update));
        runtime.stop();
        assert!(!runtime.is_current(&update));
    }

    #[test]
    fn standard_reactions_without_channel_tags_are_subscribed_and_classified() {
        let keys = Keys::generate();
        let client = TuiRelayClient::new(
            "http://localhost:3000",
            &keys.secret_key().to_secret_hex(),
            None,
        )
        .unwrap();
        let reaction =
            buzz_sdk::build_reaction(nostr::EventId::from_hex(&"a".repeat(64)).unwrap(), "+")
                .unwrap()
                .sign_with_keys(&keys)
                .unwrap();
        assert!(workspace_invalidation_filters(&client, &[], Some(0))
            .iter()
            .any(
                |filter| filter.match_event(&reaction, nostr::filter::MatchEventOptions::default())
            ));
        assert_eq!(
            live_event_for_relay_event(&reaction),
            Some(LiveEvent::ReactionsChanged {
                target_ids: vec!["a".repeat(64)]
            })
        );
        let typing = client
            .build_typing_event(&Uuid::new_v4().to_string(), Some(&"b".repeat(64)))
            .unwrap();
        assert_eq!(
            live_event_for_relay_event(&typing),
            Some(LiveEvent::Typing {
                pubkey: keys.public_key().to_hex(),
                thread_root: Some("b".repeat(64))
            })
        );
    }

    #[test]
    fn membership_notices_are_subscribed_and_classified() {
        let keys = Keys::generate();
        let client = TuiRelayClient::new(
            "http://localhost:3000",
            &keys.secret_key().to_secret_hex(),
            None,
        )
        .unwrap();
        // Notices are signed by the relay and p-tag the member. Sign with a
        // separate key: nostr's EventBuilder drops p tags matching the author.
        let relay_keys = Keys::generate();
        let channel_id = Uuid::new_v4().to_string();
        let build_notice = |kind: u32| {
            EventBuilder::new(Kind::Custom(kind as u16), "{}")
                .tags([
                    Tag::public_key(keys.public_key()),
                    Tag::parse(["h", &channel_id]).unwrap(),
                ])
                .sign_with_keys(&relay_keys)
                .unwrap()
        };
        let added = build_notice(KIND_MEMBER_ADDED_NOTIFICATION);
        let removed = build_notice(KIND_MEMBER_REMOVED_NOTIFICATION);

        for notice in [&added, &removed] {
            assert!(workspace_invalidation_filters(&client, &[], Some(0))
                .iter()
                .any(|filter| filter
                    .match_event(notice, nostr::filter::MatchEventOptions::default())));
        }
        assert_eq!(
            live_event_for_relay_event(&added),
            Some(LiveEvent::MembershipNotice {
                added: true,
                channel_id: channel_id.clone()
            })
        );
        assert_eq!(
            live_event_for_relay_event(&removed),
            Some(LiveEvent::MembershipNotice {
                added: false,
                channel_id
            })
        );

        // A notice without a channel tag still invalidates the workspace.
        let untagged = EventBuilder::new(Kind::Custom(KIND_MEMBER_ADDED_NOTIFICATION as u16), "{}")
            .sign_with_keys(&keys)
            .unwrap();
        assert_eq!(
            live_event_for_relay_event(&untagged),
            Some(LiveEvent::WorkspaceChanged)
        );
    }

    #[test]
    fn timeline_message_kind_excludes_non_timeline_events() {
        assert!(is_timeline_message_kind(KIND_STREAM_MESSAGE as u16));
        assert!(is_timeline_message_kind(KIND_STREAM_MESSAGE_V2 as u16));
        assert!(is_timeline_message_kind(KIND_FORUM_POST as u16));
        assert!(is_timeline_message_kind(KIND_FORUM_COMMENT as u16));
        assert!(is_timeline_message_kind(KIND_SYSTEM_MESSAGE as u16));
        assert!(is_timeline_message_kind(KIND_HUDDLE_STARTED as u16));
        assert!(!is_timeline_message_kind(KIND_STREAM_MESSAGE_EDIT as u16));
        assert!(!is_timeline_message_kind(7));
    }

    #[test]
    fn live_stream_identity_ignores_since_cursor() {
        let left = LiveChannelTarget {
            relay_url: "http://localhost:3000".to_string(),
            channel_id: "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string(),
            presence_pubkeys: Vec::new(),
            since: Some(10),
        };
        let right = LiveChannelTarget {
            since: Some(20),
            ..left.clone()
        };

        assert!(same_live_stream(Some(&left), Some(&right)));
        assert!(!same_live_stream(Some(&left), None));

        let workspace_left = LiveWorkspaceTarget {
            relay_url: left.relay_url.clone(),
            presence_pubkeys: left.presence_pubkeys.clone(),
            since: Some(10),
        };
        let workspace_right = LiveWorkspaceTarget {
            since: Some(20),
            ..workspace_left.clone()
        };
        assert!(same_workspace_stream(
            Some(&workspace_left),
            Some(&workspace_right)
        ));
        assert!(!same_workspace_stream(Some(&workspace_left), None));
    }

    #[test]
    fn relay_event_classifier_splits_timeline_and_workspace_events() {
        let keys = Keys::generate();
        let timeline = EventBuilder::new(Kind::Custom(KIND_STREAM_MESSAGE as u16), "hello")
            .sign_with_keys(&keys)
            .unwrap();
        let read_state = EventBuilder::new(Kind::Custom(KIND_READ_STATE as u16), "{}")
            .sign_with_keys(&keys)
            .unwrap();
        let unknown = EventBuilder::new(Kind::Custom(12345), "ignored")
            .sign_with_keys(&keys)
            .unwrap();
        let edit = EventBuilder::new(Kind::Custom(KIND_STREAM_MESSAGE_EDIT as u16), "edited")
            .tags([Tag::parse(["e", "target"]).unwrap()])
            .sign_with_keys(&keys)
            .unwrap();
        let deletion = EventBuilder::new(Kind::Custom(KIND_NIP29_DELETE_EVENT as u16), "")
            .tags([Tag::parse(["e", "target"]).unwrap()])
            .sign_with_keys(&keys)
            .unwrap();

        assert!(matches!(
            live_event_for_relay_event(&timeline),
            Some(LiveEvent::Message(_))
        ));
        assert_eq!(
            live_event_for_relay_event(&read_state),
            Some(LiveEvent::WorkspaceChanged)
        );
        let typing = EventBuilder::new(Kind::Custom(KIND_TYPING_INDICATOR as u16), "")
            .sign_with_keys(&keys)
            .unwrap();
        assert_eq!(
            live_event_for_relay_event(&typing),
            Some(LiveEvent::Typing {
                thread_root: None,
                pubkey: keys.public_key().to_hex()
            })
        );
        assert_eq!(live_event_for_relay_event(&unknown), None);
        assert!(matches!(
            live_event_for_relay_event(&edit),
            Some(LiveEvent::Edit { target_id, content, .. })
                if target_id == "target" && content == "edited"
        ));
        assert_eq!(
            live_event_for_relay_event(&deletion),
            Some(LiveEvent::Delete {
                pubkey: keys.public_key().to_hex(),
                moderator: true,
                target_ids: vec!["target".to_string()]
            })
        );
    }

    #[test]
    fn presence_update_and_snapshot_invalidate_workspace() {
        let keys = Keys::generate();
        for kind in [KIND_PRESENCE_UPDATE, KIND_PRESENCE_SNAPSHOT] {
            let event = EventBuilder::new(Kind::Custom(kind as u16), "{}")
                .sign_with_keys(&keys)
                .unwrap();
            assert_eq!(
                live_event_for_relay_event(&event),
                Some(LiveEvent::WorkspaceChanged)
            );
        }
    }

    #[test]
    fn reconnect_delay_escalates_and_caps() {
        assert_eq!(reconnect_delay(1), Duration::from_secs(1));
        assert_eq!(reconnect_delay(2), Duration::from_secs(2));
        assert_eq!(reconnect_delay(3), Duration::from_secs(4));
        assert_eq!(reconnect_delay(5), Duration::from_secs(16));
        assert_eq!(
            reconnect_delay(6),
            Duration::from_secs(LIVE_RECONNECT_MAX_DELAY_SECS)
        );
        assert_eq!(
            reconnect_delay(60),
            Duration::from_secs(LIVE_RECONNECT_MAX_DELAY_SECS)
        );
    }

    #[test]
    fn since_cursor_only_moves_forward() {
        let mut cursor = Some(10);

        advance_since_cursor(&mut cursor, 9);
        assert_eq!(cursor, Some(10));

        advance_since_cursor(&mut cursor, 12);
        assert_eq!(cursor, Some(12));

        let mut empty = None;
        advance_since_cursor(&mut empty, 5);
        assert_eq!(empty, Some(5));
    }

    #[test]
    fn sync_active_channel_reports_invalid_channel_ids() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut runtime = LiveRuntime::new(Some("not-used".to_string()), None, tx);

        runtime.sync_active_channel(Some(LiveChannelTarget {
            relay_url: "http://localhost:3000".to_string(),
            channel_id: "not-a-uuid".to_string(),
            presence_pubkeys: Vec::new(),
            since: None,
        }));

        let event = rx.try_recv().expect("invalid target should emit an error");
        assert!(
            matches!(event.event, LiveEvent::Error(message) if message.contains("invalid channel id"))
        );
    }
}
