//! Persistent, identity-scoped local Nostr read store.
//!
//! The upstream Buzz relay remains authoritative. Reads are served from LMDB
//! immediately and the exact authenticated HTTP query is revalidated in the
//! background. Accepted writes and verified live events are inserted through
//! the same store, then announced to the in-process relay.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use buzz_client::{BuzzClient, ClientError};
use buzz_core::kind::{
    KIND_DELETION, KIND_FORUM_COMMENT, KIND_FORUM_POST, KIND_GIT_ISSUE, KIND_GIT_PR_UPDATE,
    KIND_GIT_PULL_REQUEST, KIND_GIT_STATUS_CLOSED, KIND_GIT_STATUS_DRAFT, KIND_GIT_STATUS_MERGED,
    KIND_GIT_STATUS_OPEN, KIND_HUDDLE_STARTED, KIND_JOB_PROGRESS, KIND_JOB_REQUEST,
    KIND_JOB_RESULT, KIND_NIP29_DELETE_EVENT, KIND_REACTION, KIND_REPORT, KIND_STREAM_MESSAGE,
    KIND_STREAM_MESSAGE_DIFF, KIND_STREAM_MESSAGE_EDIT, KIND_STREAM_MESSAGE_V2,
    KIND_STREAM_REMINDER, KIND_SYSTEM_MESSAGE, KIND_TEXT_NOTE, KIND_THREAD_SUMMARY,
    KIND_WINDOW_BOUNDS, KIND_WORKFLOW_APPROVAL_REQUESTED, RELAY_ADMIN_ADD_MEMBER,
    RELAY_ADMIN_CHANGE_ROLE, RELAY_ADMIN_REMOVE_MEMBER,
};
use futures_util::{SinkExt, StreamExt};
use nostr::prelude::BoxedFuture;
use nostr::{Event, Filter, Kind, Timestamp};
use nostr_database::{NostrDatabase, SaveEventStatus};
use nostr_lmdb::NostrLMDB;
use nostr_relay_builder::builder::{PolicyResult, WritePolicy};
use nostr_relay_builder::{LocalRelay, RelayBuilder};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, mpsc, oneshot, Semaphore};
use tokio_tungstenite::tungstenite::protocol::Role;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

const DEMAND_SYNC_INTERVAL: Duration = Duration::from_secs(30);
const BACKGROUND_SYNC_INTERVAL: Duration = Duration::from_secs(60);
const BACKGROUND_BACKFILL_PAGE_SIZE: usize = 500;
const BACKGROUND_BACKFILL_MAX_PAGES: usize = 20;
const BACKGROUND_SYNC_CONCURRENCY: usize = 2;
const UPSTREAM_SYNC_CONCURRENCY: usize = 4;
const STATUS_CACHED: u8 = 0;
const STATUS_SYNCING: u8 = 1;
const STATUS_ONLINE: u8 = 2;
const STATUS_OFFLINE: u8 = 3;
const STATUS_DEGRADED: u8 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncStatus {
    Cached,
    Syncing,
    Online,
    Degraded,
    Offline,
}

impl SyncStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cached => "cached",
            Self::Syncing => "syncing",
            Self::Online => "online",
            Self::Degraded => "degraded",
            Self::Offline => "offline",
        }
    }
}

#[derive(Clone, Debug)]
pub enum LocalRelayEvent {
    Stored {
        count: usize,
        scope: LocalRefreshScope,
    },
    Status(SyncStatus),
    Warning(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalRefreshScope {
    Active,
    Full,
    Passive,
}

struct SyncDemand {
    key: String,
    filters: Vec<Value>,
    active: bool,
    client_override: Option<BuzzClient>,
}

#[derive(Clone, Debug)]
pub struct LocalRelayConfig {
    pub enabled: bool,
    pub root: PathBuf,
}

impl LocalRelayConfig {
    pub fn platform_default() -> Self {
        let root = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("buzz-tui")
            .join("local-relay");
        Self {
            enabled: true,
            root,
        }
    }
}

#[derive(Debug, Default)]
struct GlobalState {
    config: Option<LocalRelayConfig>,
    active_key: Option<String>,
    runtimes: HashMap<String, Arc<LocalRelayRuntime>>,
}

static GLOBAL: OnceLock<RwLock<GlobalState>> = OnceLock::new();

fn global() -> &'static RwLock<GlobalState> {
    GLOBAL.get_or_init(|| RwLock::new(GlobalState::default()))
}

pub fn configure(config: LocalRelayConfig) {
    if let Ok(mut state) = global().write() {
        state.config = Some(config);
    }
}

pub fn enabled() -> bool {
    global()
        .read()
        .ok()
        .and_then(|state| state.config.as_ref().map(|config| config.enabled))
        .unwrap_or(true)
}

pub async fn activate(
    relay_url: &str,
    identity_pubkey: &str,
) -> Result<Arc<LocalRelayRuntime>, String> {
    let (config, key) = {
        let state = global()
            .read()
            .map_err(|_| "local relay configuration lock poisoned".to_string())?;
        let config = state
            .config
            .clone()
            .unwrap_or_else(LocalRelayConfig::platform_default);
        if !config.enabled {
            return Err("local relay disabled".to_string());
        }
        (config, namespace_key(relay_url, identity_pubkey))
    };

    if let Some(runtime) = global()
        .read()
        .ok()
        .and_then(|state| state.runtimes.get(&key).cloned())
    {
        if let Ok(mut state) = global().write() {
            state.active_key = Some(key);
        }
        return Ok(runtime);
    }

    let runtime = Arc::new(LocalRelayRuntime::open(
        &config.root,
        relay_url,
        identity_pubkey,
    )?);
    if let Ok(mut state) = global().write() {
        if let Some(previous) = state.active_key.replace(key.clone()) {
            if previous != key {
                if let Some(old) = state.runtimes.remove(&previous) {
                    old.shutdown();
                }
            }
        }
        state.runtimes.insert(key, runtime.clone());
    }
    Ok(runtime)
}

pub fn active_for(relay_url: &str, identity_pubkey: &str) -> Option<Arc<LocalRelayRuntime>> {
    let key = namespace_key(relay_url, identity_pubkey);
    global().read().ok().and_then(|state| {
        (state.active_key.as_deref() == Some(key.as_str()))
            .then(|| state.runtimes.get(&key).cloned())
            .flatten()
    })
}

pub fn deactivate() {
    if let Ok(mut state) = global().write() {
        if let Some(key) = state.active_key.take() {
            if let Some(runtime) = state.runtimes.remove(&key) {
                runtime.shutdown();
            }
        }
    }
}

pub fn log_active(message: &str) {
    let runtime = global().read().ok().and_then(|state| {
        state
            .active_key
            .as_ref()
            .and_then(|key| state.runtimes.get(key))
            .cloned()
    });
    if let Some(runtime) = runtime {
        runtime.log(message);
    }
}

pub fn namespace_key(relay_url: &str, identity_pubkey: &str) -> String {
    let relay = relay_url.trim().trim_end_matches('/').to_ascii_lowercase();
    let mut digest = Sha256::new();
    digest.update(relay.as_bytes());
    digest.update([0]);
    digest.update(identity_pubkey.to_ascii_lowercase().as_bytes());
    hex::encode(digest.finalize())
}

#[derive(Debug, Default)]
pub struct RelayMetrics {
    local_queries: AtomicU64,
    local_query_micros: AtomicU64,
    upstream_queries: AtomicU64,
    upstream_query_micros: AtomicU64,
    stored_events: AtomicU64,
    projections: AtomicU64,
    projection_micros: AtomicU64,
    renders: AtomicU64,
    render_micros: AtomicU64,
}

#[derive(Clone, Default)]
struct AuthenticatedUpstreamWritePolicy {
    inner: Arc<AuthenticatedUpstreamWritePolicyInner>,
}

#[derive(Default)]
struct AuthenticatedUpstreamWritePolicyInner {
    client: RwLock<Option<BuzzClient>>,
    outcomes: Mutex<HashMap<String, Result<Value, String>>>,
}

impl std::fmt::Debug for AuthenticatedUpstreamWritePolicy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthenticatedUpstreamWritePolicy")
            .finish_non_exhaustive()
    }
}

impl AuthenticatedUpstreamWritePolicy {
    fn set_client(&self, client: BuzzClient) {
        if let Ok(mut current) = self.inner.client.write() {
            *current = Some(client);
        }
    }

    fn client(&self) -> Option<BuzzClient> {
        self.inner
            .client
            .read()
            .ok()
            .and_then(|client| client.clone())
    }

    fn take_outcome(&self, event_id: &str) -> Option<Result<Value, String>> {
        self.inner
            .outcomes
            .lock()
            .ok()
            .and_then(|mut outcomes| outcomes.remove(event_id))
    }

    fn store_outcome(&self, event_id: String, outcome: Result<Value, String>) {
        if let Ok(mut outcomes) = self.inner.outcomes.lock() {
            outcomes.insert(event_id, outcome);
        }
    }
}

impl WritePolicy for AuthenticatedUpstreamWritePolicy {
    fn admit_event<'a>(
        &'a self,
        event: &'a Event,
        _addr: &'a SocketAddr,
    ) -> BoxedFuture<'a, PolicyResult> {
        Box::pin(async move {
            let Some(client) = self.client() else {
                let message = "authenticated upstream client is unavailable".to_string();
                self.store_outcome(event.id.to_hex(), Err(message.clone()));
                return PolicyResult::Reject(message);
            };

            let outcome = forward_authoritative_event(&client, event).await;
            let policy_result = match &outcome {
                Ok(_) => PolicyResult::Accept,
                Err(error) => PolicyResult::Reject(error.clone()),
            };
            self.store_outcome(event.id.to_hex(), outcome);
            policy_result
        })
    }
}

async fn forward_authoritative_event(client: &BuzzClient, event: &Event) -> Result<Value, String> {
    if event.kind.is_ephemeral() {
        client
            .publish_ephemeral(event.clone())
            .await
            .map_err(|error| error.to_string())?;
        return Ok(json!({
            "accepted": true,
            "message": "",
            "event_id": event.id.to_hex(),
        }));
    }

    match client.submit_event(event.clone()).await {
        Ok(response) => serde_json::to_value(response)
            .map_err(|error| format!("serialize upstream write response: {error}")),
        Err(error @ ClientError::DeliveryUnknown { .. }) if delivery_reconciliation_safe(event) => {
            let found = client
                .query_values(&[json!({
                    "ids": [event.id.to_hex()],
                    "limit": 1,
                })])
                .await
                .ok()
                .into_iter()
                .flatten()
                .any(|value| {
                    value.get("id").and_then(Value::as_str) == Some(event.id.to_hex().as_str())
                });
            if found {
                Ok(json!({
                    "accepted": true,
                    "message": "delivery reconciled by event id",
                    "event_id": event.id.to_hex(),
                }))
            } else {
                Err(error.to_string())
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

fn delivery_reconciliation_safe(event: &Event) -> bool {
    !matches!(
        u32::from(event.kind.as_u16()),
        KIND_REPORT | RELAY_ADMIN_ADD_MEMBER | RELAY_ADMIN_CHANGE_ROLE | RELAY_ADMIN_REMOVE_MEMBER
    )
}

#[derive(Debug)]
pub struct LocalRelayRuntime {
    path: PathBuf,
    log_path: PathBuf,
    identity_pubkey: String,
    database: Arc<NostrLMDB>,
    relay: LocalRelay,
    write_policy: AuthenticatedUpstreamWritePolicy,
    write_sender: mpsc::Sender<RelayWriteRequest>,
    connection_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    sync_demand_sender: mpsc::Sender<SyncDemand>,
    sync_demand_receiver: Mutex<Option<mpsc::Receiver<SyncDemand>>>,
    sync_coordinator_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    in_flight: Mutex<HashSet<String>>,
    last_started: Mutex<HashMap<String, Instant>>,
    background_in_flight: Mutex<HashSet<String>>,
    background_last_started: Mutex<HashMap<String, Instant>>,
    background_completed: Mutex<HashSet<String>>,
    background_slots: Arc<Semaphore>,
    upstream_slots: Arc<Semaphore>,
    authoritative_ids: Mutex<HashMap<String, BTreeSet<String>>>,
    authoritative_overlays: Mutex<HashMap<String, Vec<Value>>>,
    revoked_queries: Mutex<HashSet<String>>,
    visible_channels: Mutex<Option<BTreeSet<String>>>,
    status: AtomicU8,
    sync_succeeded: AtomicBool,
    sync_failed: AtomicBool,
    notifications: broadcast::Sender<LocalRelayEvent>,
    metrics: RelayMetrics,
}

impl LocalRelayRuntime {
    pub(crate) fn open(
        root: &Path,
        relay_url: &str,
        identity_pubkey: &str,
    ) -> Result<Self, String> {
        ensure_private_directory(root)?;
        let namespace = namespace_key(relay_url, identity_pubkey);
        let path = root.join(&namespace);
        ensure_private_directory(&path)?;
        let log_path = path.join("relay.log");
        ensure_private_file(&log_path)?;
        let database = Arc::new(
            NostrLMDB::builder(&path)
                .map_size(1024 * 1024 * 1024)
                .build()
                .map_err(|error| format!("open local relay database: {error}"))?,
        );
        let write_policy = AuthenticatedUpstreamWritePolicy::default();
        let relay = LocalRelay::new(
            RelayBuilder::default()
                .database(database.clone())
                .write_policy(write_policy.clone()),
        );
        let (notifications, _) = broadcast::channel(256);
        let (write_sender, connection_task) = spawn_in_process_connection(relay.clone());
        let (sync_demand_sender, sync_demand_receiver) = mpsc::channel(256);
        let runtime = Self {
            path,
            log_path,
            identity_pubkey: identity_pubkey.to_ascii_lowercase(),
            database,
            relay,
            write_policy,
            write_sender,
            connection_task: Mutex::new(Some(connection_task)),
            sync_demand_sender,
            sync_demand_receiver: Mutex::new(Some(sync_demand_receiver)),
            sync_coordinator_task: Mutex::new(None),
            in_flight: Mutex::new(HashSet::new()),
            last_started: Mutex::new(HashMap::new()),
            background_in_flight: Mutex::new(HashSet::new()),
            background_last_started: Mutex::new(HashMap::new()),
            background_completed: Mutex::new(HashSet::new()),
            background_slots: Arc::new(Semaphore::new(BACKGROUND_SYNC_CONCURRENCY)),
            upstream_slots: Arc::new(Semaphore::new(UPSTREAM_SYNC_CONCURRENCY)),
            authoritative_ids: Mutex::new(HashMap::new()),
            authoritative_overlays: Mutex::new(HashMap::new()),
            revoked_queries: Mutex::new(HashSet::new()),
            visible_channels: Mutex::new(None),
            status: AtomicU8::new(STATUS_CACHED),
            sync_succeeded: AtomicBool::new(false),
            sync_failed: AtomicBool::new(false),
            notifications,
            metrics: RelayMetrics::default(),
        };
        runtime.log("cache initialized; transport=in-process; listener=disabled");
        Ok(runtime)
    }

    pub fn set_upstream_client(&self, client: BuzzClient) {
        self.write_policy.set_client(client);
    }

    /// Submit a TUI-created event over the relay's in-process WebSocket.
    ///
    /// The configured write policy forwards to Buzz first. The relay only
    /// persists and broadcasts after that policy reports upstream acceptance.
    pub async fn submit_event(self: &Arc<Self>, event: &Event) -> Result<Value, String> {
        let (response_tx, response_rx) = oneshot::channel();
        self.write_sender
            .send(RelayWriteRequest {
                event: event.clone(),
                response: response_tx,
            })
            .await
            .map_err(|_| "local relay write connection is unavailable".to_string())?;
        let acknowledgement = response_rx
            .await
            .map_err(|_| "local relay write acknowledgement was lost".to_string())??;
        let outcome = self.write_policy.take_outcome(&event.id.to_hex());

        if acknowledgement.accepted {
            let newly_stored =
                !event.kind.is_ephemeral() && !acknowledgement.message.contains("duplicate");
            self.metrics
                .stored_events
                .fetch_add(u64::from(newly_stored), Ordering::Relaxed);
            self.log(&format!(
                "write accepted id={} kind={} ephemeral={}",
                event.id,
                event.kind,
                event.kind.is_ephemeral()
            ));
            let response = outcome.and_then(Result::ok).unwrap_or_else(|| {
                json!({
                    "accepted": true,
                    "message": acknowledgement.message,
                    "event_id": event.id.to_hex(),
                })
            });
            if newly_stored {
                let _ = self.notifications.send(LocalRelayEvent::Stored {
                    count: 1,
                    scope: refresh_scope_for_event(event),
                });
            }
            return Ok(response);
        }

        let error = match outcome {
            Some(Ok(mut response)) => {
                let warning = format!(
                    "upstream accepted event {}, but local cache persistence failed: {}",
                    event.id, acknowledgement.message
                );
                self.warn(warning.clone());
                if let Some(object) = response.as_object_mut() {
                    object.insert("cache_warning".to_string(), Value::String(warning));
                }
                self.register_sync_demand(vec![json!({
                    "ids": [event.id.to_hex()],
                    "limit": 1,
                })]);
                return Ok(response);
            }
            Some(Err(error)) => error,
            None => acknowledgement.message,
        };
        self.log(&format!(
            "write rejected id={} kind={} error={}",
            event.id,
            event.kind,
            sanitize_log(&error)
        ));
        Err(error)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn status(&self) -> SyncStatus {
        match self.status.load(Ordering::Relaxed) {
            STATUS_SYNCING => SyncStatus::Syncing,
            STATUS_ONLINE => SyncStatus::Online,
            STATUS_DEGRADED => SyncStatus::Degraded,
            STATUS_OFFLINE => SyncStatus::Offline,
            _ => SyncStatus::Cached,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LocalRelayEvent> {
        self.notifications.subscribe()
    }

    pub fn record_projection(&self, elapsed: Duration) {
        self.metrics.projections.fetch_add(1, Ordering::Relaxed);
        self.metrics
            .projection_micros
            .fetch_add(duration_micros(elapsed), Ordering::Relaxed);
    }

    pub fn record_render(&self, elapsed: Duration) {
        self.metrics.renders.fetch_add(1, Ordering::Relaxed);
        self.metrics
            .render_micros
            .fetch_add(duration_micros(elapsed), Ordering::Relaxed);
    }

    pub fn metrics_log_line(&self) -> String {
        format!(
            "local_queries={} local_query_us={} upstream_syncs={} upstream_sync_us={} projections={} projection_us={} renders={} render_us={} stored_events={}",
            self.metrics.local_queries.load(Ordering::Relaxed),
            self.metrics.local_query_micros.load(Ordering::Relaxed),
            self.metrics.upstream_queries.load(Ordering::Relaxed),
            self.metrics.upstream_query_micros.load(Ordering::Relaxed),
            self.metrics.projections.load(Ordering::Relaxed),
            self.metrics.projection_micros.load(Ordering::Relaxed),
            self.metrics.renders.load(Ordering::Relaxed),
            self.metrics.render_micros.load(Ordering::Relaxed),
            self.metrics.stored_events.load(Ordering::Relaxed),
        )
    }

    pub async fn query_values(&self, filters: &[Value]) -> Result<Value, String> {
        let started = Instant::now();
        let result = LocalBuzzQueryEngine::new(&*self.database)
            .query(
                filters,
                &self.identity_pubkey,
                &self.authoritative_ids,
                &self.authoritative_overlays,
                &self.revoked_queries,
                &self.visible_channels,
            )
            .await;
        self.metrics.local_queries.fetch_add(1, Ordering::Relaxed);
        self.metrics
            .local_query_micros
            .fetch_add(duration_micros(started.elapsed()), Ordering::Relaxed);
        result.map(Value::Array)
    }

    /// Register a local query as demand for the relay-owned sync coordinator.
    ///
    /// The local result has already been returned to the caller. This method
    /// only records interest; one central coordinator handles priority,
    /// deduplication, throttling, and bounded upstream execution.
    pub fn register_sync_demand(self: &Arc<Self>, filters: Vec<Value>) {
        self.enqueue_sync_demand(filters, None);
    }

    fn enqueue_sync_demand(
        self: &Arc<Self>,
        filters: Vec<Value>,
        client_override: Option<BuzzClient>,
    ) {
        self.ensure_sync_coordinator();
        let demand = SyncDemand {
            key: query_key(&filters),
            active: refresh_scope_for_filters(&filters) == LocalRefreshScope::Active,
            filters,
            client_override,
        };
        match self.sync_demand_sender.try_send(demand) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.log("sync coordinator demand queue full; demand deferred");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.warn("upstream sync coordinator is unavailable");
            }
        }
    }

    fn ensure_sync_coordinator(self: &Arc<Self>) {
        let Ok(mut task) = self.sync_coordinator_task.lock() else {
            return;
        };
        if task.is_some() {
            return;
        }
        let receiver = self
            .sync_demand_receiver
            .lock()
            .ok()
            .and_then(|mut receiver| receiver.take());
        let Some(receiver) = receiver else {
            return;
        };
        let runtime = self.clone();
        *task = Some(tokio::spawn(async move {
            runtime.run_sync_coordinator(receiver).await;
        }));
    }

    async fn run_sync_coordinator(self: Arc<Self>, mut receiver: mpsc::Receiver<SyncDemand>) {
        let mut active_queue = VecDeque::<SyncDemand>::new();
        let mut normal_queue = VecDeque::<SyncDemand>::new();
        let mut pending = HashSet::new();
        let mut workers = tokio::task::JoinSet::new();
        self.log("sync coordinator started");

        loop {
            while workers.len() < UPSTREAM_SYNC_CONCURRENCY {
                let demand = active_queue
                    .pop_front()
                    .or_else(|| normal_queue.pop_front());
                let Some(demand) = demand else {
                    break;
                };
                pending.remove(&demand.key);
                let now = Instant::now();
                let throttled = self
                    .last_started
                    .lock()
                    .ok()
                    .and_then(|last_started| last_started.get(&demand.key).copied())
                    .is_some_and(|last| now.duration_since(last) < DEMAND_SYNC_INTERVAL);
                let already_running = self
                    .in_flight
                    .lock()
                    .is_ok_and(|in_flight| in_flight.contains(&demand.key));
                if throttled || already_running {
                    continue;
                }
                if let Ok(mut last_started) = self.last_started.lock() {
                    last_started.insert(demand.key.clone(), now);
                } else {
                    continue;
                }
                if let Ok(mut in_flight) = self.in_flight.lock() {
                    in_flight.insert(demand.key.clone());
                } else {
                    continue;
                }
                self.begin_sync();
                let runtime = self.clone();
                workers.spawn(async move {
                    let key = demand.key;
                    let client = demand
                        .client_override
                        .or_else(|| runtime.write_policy.client());
                    match client {
                        Some(client) => {
                            runtime
                                .clone()
                                .execute_revalidation(client, key.clone(), demand.filters)
                                .await;
                        }
                        None => {
                            runtime.sync_failed.store(true, Ordering::Relaxed);
                            runtime.warn("upstream sync client is unavailable");
                        }
                    }
                    key
                });
            }

            tokio::select! {
                demand = receiver.recv() => {
                    let Some(demand) = demand else {
                        break;
                    };
                    let already_running = self
                        .in_flight
                        .lock()
                        .is_ok_and(|in_flight| in_flight.contains(&demand.key));
                    if pending.insert(demand.key.clone()) && !already_running {
                        if demand.active {
                            active_queue.push_back(demand);
                        } else {
                            normal_queue.push_back(demand);
                        }
                    } else if already_running {
                        pending.remove(&demand.key);
                    }
                }
                completed = workers.join_next(), if !workers.is_empty() => {
                    if let Some(Ok(key)) = completed {
                        if let Ok(mut in_flight) = self.in_flight.lock() {
                            in_flight.remove(&key);
                        }
                    }
                    self.set_status(self.settled_sync_status());
                }
            }
        }

        workers.abort_all();
        self.log("sync coordinator stopped");
    }

    #[cfg(test)]
    fn schedule_revalidation(self: &Arc<Self>, client: BuzzClient, filters: Vec<Value>) {
        self.set_upstream_client(client.clone());
        self.enqueue_sync_demand(filters, Some(client));
    }

    async fn execute_revalidation(
        self: Arc<Self>,
        client: BuzzClient,
        key: String,
        filters: Vec<Value>,
    ) {
        let runtime = self;
        let Ok(_permit) = runtime.upstream_slots.clone().acquire_owned().await else {
            runtime.sync_failed.store(true, Ordering::Relaxed);
            runtime.warn("upstream sync concurrency limiter closed");
            return;
        };
        let started = Instant::now();
        runtime
            .metrics
            .upstream_queries
            .fetch_add(1, Ordering::Relaxed);
        let membership_scope = is_membership_scope(&filters, &runtime.identity_pubkey);
        let result = client.query_values(&filters).await;
        runtime
            .metrics
            .upstream_query_micros
            .fetch_add(duration_micros(started.elapsed()), Ordering::Relaxed);

        match result {
            Ok(values) => {
                runtime.sync_succeeded.store(true, Ordering::Relaxed);
                let received = values.len();
                let mut ids = BTreeSet::new();
                let mut overlays = Vec::new();
                let mut visible_channels = BTreeSet::new();
                let mut stored = 0usize;
                for value in values {
                    let Ok(event) = serde_json::from_value::<Event>(value.clone()) else {
                        continue;
                    };
                    if event.verify().is_err() {
                        continue;
                    }
                    if matches!(
                        u32::from(event.kind.as_u16()),
                        KIND_THREAD_SUMMARY | KIND_WINDOW_BOUNDS
                    ) {
                        // NIP-CW overlays are freshly signed for each
                        // response. Keep the latest authoritative envelope
                        // in memory, but do not persist each equivalent
                        // signature as a new cache event.
                        overlays.push(value);
                        continue;
                    }
                    ids.insert(event.id.to_hex());
                    if membership_scope {
                        if let Some(channel) = tag_value(&event, "d") {
                            visible_channels.insert(channel);
                        }
                    }
                    if runtime.save_verified_event(&event).await.unwrap_or(false) {
                        stored += 1;
                    }
                }
                let projection_changed = runtime
                    .authoritative_ids
                    .lock()
                    .ok()
                    .and_then(|mut snapshots| snapshots.insert(key.clone(), ids.clone()))
                    .as_ref()
                    != Some(&ids);
                let overlays_changed = runtime
                    .authoritative_overlays
                    .lock()
                    .ok()
                    .map(|mut snapshots| {
                        let changed = snapshots
                            .get(&key)
                            .is_none_or(|previous| !same_overlay_projection(previous, &overlays));
                        snapshots.insert(key.clone(), overlays);
                        changed
                    })
                    .unwrap_or(false);
                let visibility_changed = if membership_scope {
                    runtime
                        .visible_channels
                        .lock()
                        .ok()
                        .map(|mut current| {
                            let changed = current.as_ref() != Some(&visible_channels);
                            *current = Some(visible_channels);
                            changed
                        })
                        .unwrap_or(false)
                } else {
                    false
                };
                if let Ok(mut revoked) = runtime.revoked_queries.lock() {
                    revoked.remove(&key);
                }
                runtime.log(&format!(
                    "sync complete query={} received={} stored={stored}",
                    &key[..12],
                    received
                ));
                if stored > 0 || projection_changed || overlays_changed || visibility_changed {
                    let _ = runtime.notifications.send(LocalRelayEvent::Stored {
                        count: stored,
                        scope: refresh_scope_for_filters(&filters),
                    });
                }
            }
            Err(error) => {
                if access_revoked(&error) {
                    if let Ok(mut revoked) = runtime.revoked_queries.lock() {
                        revoked.insert(key.clone());
                    }
                    if membership_scope {
                        if let Ok(mut visible) = runtime.visible_channels.lock() {
                            *visible = Some(BTreeSet::new());
                        }
                    }
                    let _ = runtime.notifications.send(LocalRelayEvent::Stored {
                        count: 0,
                        scope: LocalRefreshScope::Full,
                    });
                }
                runtime.sync_failed.store(true, Ordering::Relaxed);
                let error = sanitize_log(&error.to_string());
                runtime.log(&format!(
                    "sync failed query={} {} error={error}",
                    &key[..12],
                    query_shape(&filters)
                ));
                let _ = runtime.notifications.send(LocalRelayEvent::Warning(format!(
                    "upstream sync failed: {error}"
                )));
            }
        }
    }

    /// Warm every joined channel without waiting for the user to open it.
    ///
    /// The first pass paginates a bounded history; later calls fetch only the
    /// newest page and are throttled per channel. A semaphore limits the load
    /// this work adds alongside interactive relay queries.
    pub fn schedule_background_sync<I>(self: &Arc<Self>, channel_ids: I)
    where
        I: IntoIterator<Item = String>,
    {
        let Some(client) = self.write_policy.client() else {
            return;
        };
        let now = Instant::now();
        let channel_ids = channel_ids
            .into_iter()
            .map(|channel_id| channel_id.trim().to_string())
            .filter(|channel_id| !channel_id.is_empty())
            .collect::<BTreeSet<_>>();

        for channel_id in channel_ids {
            let should_start = {
                let Ok(mut in_flight) = self.background_in_flight.lock() else {
                    continue;
                };
                if in_flight.contains(&channel_id) {
                    false
                } else {
                    let Ok(mut last_started) = self.background_last_started.lock() else {
                        continue;
                    };
                    if last_started
                        .get(&channel_id)
                        .is_some_and(|last| now.duration_since(*last) < BACKGROUND_SYNC_INTERVAL)
                    {
                        false
                    } else {
                        last_started.insert(channel_id.clone(), now);
                        in_flight.insert(channel_id.clone());
                        true
                    }
                }
            };
            if !should_start {
                continue;
            }

            let full_backfill = self
                .background_completed
                .lock()
                .ok()
                .is_none_or(|completed| !completed.contains(&channel_id));
            self.begin_sync();

            let runtime = self.clone();
            let client = client.clone();
            tokio::spawn(async move {
                let permit = runtime.background_slots.clone().acquire_owned().await;
                let result = match permit {
                    Ok(_background_permit) => {
                        match runtime.upstream_slots.clone().acquire_owned().await {
                            Ok(_upstream_permit) => {
                                runtime
                                    .backfill_channel(&client, &channel_id, full_backfill)
                                    .await
                            }
                            Err(_) => Err("upstream sync concurrency limiter closed".to_string()),
                        }
                    }
                    Err(_) => Err("background sync semaphore closed".to_string()),
                };

                match result {
                    Ok((stored, pages)) => {
                        runtime.sync_succeeded.store(true, Ordering::Relaxed);
                        if full_backfill {
                            if let Ok(mut completed) = runtime.background_completed.lock() {
                                completed.insert(channel_id.clone());
                            }
                        }
                        runtime.log(&format!(
                            "background sync complete channel={} mode={} pages={pages} stored={stored}",
                            channel_id,
                            if full_backfill { "backfill" } else { "head" }
                        ));
                        if stored > 0 {
                            let _ = runtime.notifications.send(LocalRelayEvent::Stored {
                                count: stored,
                                scope: LocalRefreshScope::Passive,
                            });
                        }
                    }
                    Err(error) => {
                        runtime.sync_failed.store(true, Ordering::Relaxed);
                        let error = sanitize_log(&error);
                        runtime.log(&format!(
                            "background sync failed channel={channel_id} error={error}"
                        ));
                        let _ = runtime.notifications.send(LocalRelayEvent::Warning(format!(
                            "upstream sync failed for channel {channel_id}: {error}"
                        )));
                    }
                }

                if let Ok(mut in_flight) = runtime.background_in_flight.lock() {
                    in_flight.remove(&channel_id);
                }
                runtime.set_status(runtime.settled_sync_status());
            });
        }
    }

    async fn backfill_channel(
        &self,
        client: &BuzzClient,
        channel_id: &str,
        full_backfill: bool,
    ) -> Result<(usize, usize), String> {
        let max_pages = if full_backfill {
            BACKGROUND_BACKFILL_MAX_PAGES
        } else {
            1
        };
        let mut until = None;
        let mut stored = 0usize;
        let mut pages = 0usize;

        for _ in 0..max_pages {
            let filter = background_channel_filter(channel_id, until);
            let started = Instant::now();
            self.metrics
                .upstream_queries
                .fetch_add(1, Ordering::Relaxed);
            let values = client
                .query_values(&[filter])
                .await
                .map_err(|error| error.to_string())?;
            self.metrics
                .upstream_query_micros
                .fetch_add(duration_micros(started.elapsed()), Ordering::Relaxed);
            pages += 1;

            let received = values.len();
            let mut oldest = None::<u64>;
            for value in values {
                let Ok(event) = serde_json::from_value::<Event>(value) else {
                    continue;
                };
                if event.verify().is_err() {
                    continue;
                }
                oldest = Some(
                    oldest
                        .unwrap_or(event.created_at.as_secs())
                        .min(event.created_at.as_secs()),
                );
                if self.save_verified_event(&event).await.unwrap_or(false) {
                    stored += 1;
                }
            }

            if received < BACKGROUND_BACKFILL_PAGE_SIZE {
                break;
            }
            let Some(next_until) = oldest.and_then(|oldest| oldest.checked_sub(1)) else {
                break;
            };
            if until.is_some_and(|current| next_until >= current) {
                break;
            }
            until = Some(next_until);
        }

        Ok((stored, pages))
    }

    fn settled_sync_status(&self) -> SyncStatus {
        let demand_sync_active = self
            .in_flight
            .lock()
            .is_ok_and(|in_flight| !in_flight.is_empty());
        let background_active = self
            .background_in_flight
            .lock()
            .is_ok_and(|in_flight| !in_flight.is_empty());
        if demand_sync_active || background_active {
            SyncStatus::Syncing
        } else {
            match (
                self.sync_succeeded.load(Ordering::Relaxed),
                self.sync_failed.load(Ordering::Relaxed),
            ) {
                (true, true) => SyncStatus::Degraded,
                (false, true) => SyncStatus::Offline,
                _ => SyncStatus::Online,
            }
        }
    }

    pub async fn save_upstream_event(&self, event: &Event) -> Result<bool, String> {
        event
            .verify()
            .map_err(|error| format!("reject invalid upstream event: {error}"))?;
        let stored = self.save_verified_event(event).await?;
        if stored {
            let _ = self.notifications.send(LocalRelayEvent::Stored {
                count: 1,
                scope: refresh_scope_for_event(event),
            });
        }
        Ok(stored)
    }

    async fn save_verified_event(&self, event: &Event) -> Result<bool, String> {
        let status = self
            .database
            .save_event(event)
            .await
            .map_err(|error| format!("persist local relay event: {error}"))?;
        let stored = matches!(status, SaveEventStatus::Success);
        if stored {
            self.metrics.stored_events.fetch_add(1, Ordering::Relaxed);
            self.relay.notify_event(event.clone());
            self.log(&format!("event stored id={} kind={}", event.id, event.kind));
        }
        Ok(stored)
    }

    pub fn warn(&self, warning: impl Into<String>) {
        let warning = warning.into();
        self.log(&format!("warning {}", sanitize_log(&warning)));
        let _ = self.notifications.send(LocalRelayEvent::Warning(warning));
    }

    fn begin_sync(&self) {
        if self.status() != SyncStatus::Syncing {
            self.sync_succeeded.store(false, Ordering::Relaxed);
            self.sync_failed.store(false, Ordering::Relaxed);
        }
        self.set_status(SyncStatus::Syncing);
    }

    fn set_status(&self, status: SyncStatus) {
        let encoded = match status {
            SyncStatus::Cached => STATUS_CACHED,
            SyncStatus::Syncing => STATUS_SYNCING,
            SyncStatus::Online => STATUS_ONLINE,
            SyncStatus::Degraded => STATUS_DEGRADED,
            SyncStatus::Offline => STATUS_OFFLINE,
        };
        if self.status.swap(encoded, Ordering::Relaxed) != encoded {
            self.log(&format!("status {}", status.as_str()));
            let _ = self.notifications.send(LocalRelayEvent::Status(status));
        }
    }

    fn log(&self, message: &str) {
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        else {
            return;
        };
        let timestamp = Timestamp::now().as_secs();
        let _ = writeln!(file, "{timestamp} {}", sanitize_log(message));
    }

    pub fn shutdown(&self) {
        self.relay.shutdown();
        if let Ok(mut task) = self.sync_coordinator_task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
        if let Ok(mut task) = self.connection_task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
    }
}

impl Drop for LocalRelayRuntime {
    fn drop(&mut self) {
        self.relay.shutdown();
        if let Ok(task) = self.sync_coordinator_task.get_mut() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
        if let Ok(task) = self.connection_task.get_mut() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
    }
}

struct RelayWriteRequest {
    event: Event,
    response: oneshot::Sender<Result<RelayWriteAcknowledgement, String>>,
}

struct RelayWriteAcknowledgement {
    accepted: bool,
    message: String,
}

fn spawn_in_process_connection(
    relay: LocalRelay,
) -> (mpsc::Sender<RelayWriteRequest>, tokio::task::JoinHandle<()>) {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (write_sender, mut write_receiver) = mpsc::channel::<RelayWriteRequest>(64);
    let task = tokio::spawn(async move {
        let server_relay = relay.clone();
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let server_task = tokio::spawn(async move {
            server_relay
                .take_connection(server, address)
                .await
                .map_err(|error| error.to_string())
        });
        let mut websocket = WebSocketStream::from_raw_socket(client, Role::Client, None).await;

        while let Some(request) = write_receiver.recv().await {
            let event_id = request.event.id.to_hex();
            let payload = json!(["EVENT", request.event]).to_string();
            if let Err(error) = websocket.send(Message::Text(payload.into())).await {
                let _ = request
                    .response
                    .send(Err(format!("send event to local relay: {error}")));
                continue;
            }

            let acknowledgement = loop {
                let Some(message) = websocket.next().await else {
                    break Err("local relay WebSocket closed before acknowledgement".to_string());
                };
                let message =
                    match message.map_err(|error| format!("read local relay response: {error}")) {
                        Ok(message) => message,
                        Err(error) => break Err(error),
                    };
                let Ok(text) = message.into_text() else {
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let Some(values) = value.as_array() else {
                    continue;
                };
                if values.first().and_then(Value::as_str) != Some("OK")
                    || values.get(1).and_then(Value::as_str) != Some(event_id.as_str())
                {
                    continue;
                }
                break Ok(RelayWriteAcknowledgement {
                    accepted: values.get(2).and_then(Value::as_bool).unwrap_or(false),
                    message: values
                        .get(3)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            };
            let _ = request.response.send(acknowledgement);
        }

        let _ = websocket.close(None).await;
        relay.shutdown();
        server_task.abort();
    });
    (write_sender, task)
}

fn ensure_private_directory(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path)
        .map_err(|error| format!("create local relay directory {}: {error}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(
            |error| {
                format!(
                    "set local relay directory permissions {}: {error}",
                    path.display()
                )
            },
        )?;
    }
    Ok(())
}

fn ensure_private_file(path: &Path) -> Result<(), String> {
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("create local relay log {}: {error}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(
            |error| {
                format!(
                    "set local relay log permissions {}: {error}",
                    path.display()
                )
            },
        )?;
    }
    Ok(())
}

fn sanitize_log(message: &str) -> String {
    message
        .chars()
        .filter(|character| !character.is_control() || *character == ' ')
        .take(500)
        .collect()
}

fn query_key(filters: &[Value]) -> String {
    let bytes = serde_json::to_vec(filters).unwrap_or_default();
    hex::encode(Sha256::digest(bytes))
}

fn query_shape(filters: &[Value]) -> String {
    let kinds = filters
        .iter()
        .filter_map(|filter| filter.get("kinds").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_u64)
        .collect::<BTreeSet<_>>();
    let fields = [
        "authors",
        "ids",
        "#h",
        "#e",
        "#p",
        "#d",
        "search",
        "top_level",
        "include_summaries",
        "feed_types",
        "before_id",
        "until",
        "since",
    ]
    .into_iter()
    .filter(|field| filters.iter().any(|filter| filter.get(*field).is_some()))
    .collect::<Vec<_>>();
    let kinds = kinds
        .into_iter()
        .map(|kind| kind.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let fields = fields.join(",");
    format!(
        "filters={} kinds={} fields={}",
        filters.len(),
        if kinds.is_empty() { "-" } else { &kinds },
        if fields.is_empty() { "-" } else { &fields }
    )
}

fn same_overlay_projection(left: &[Value], right: &[Value]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            ["kind", "content", "tags"]
                .into_iter()
                .all(|field| left.get(field) == right.get(field))
        })
}

fn background_channel_filter(channel_id: &str, until: Option<u64>) -> Value {
    let mut filter = json!({
        "kinds": [
            KIND_STREAM_MESSAGE,
            KIND_STREAM_MESSAGE_V2,
            KIND_STREAM_MESSAGE_EDIT,
            KIND_REACTION,
            KIND_DELETION,
            KIND_NIP29_DELETE_EVENT,
            KIND_STREAM_MESSAGE_DIFF,
            KIND_FORUM_POST,
            KIND_FORUM_COMMENT,
            KIND_SYSTEM_MESSAGE,
            KIND_HUDDLE_STARTED,
        ],
        "#h": [channel_id],
        "limit": BACKGROUND_BACKFILL_PAGE_SIZE,
    });
    if let Some(until) = until {
        filter["until"] = json!(until);
    }
    filter
}

fn refresh_scope_for_filters(filters: &[Value]) -> LocalRefreshScope {
    if !filters.is_empty()
        && filters
            .iter()
            .all(|filter| filter.get("#h").and_then(Value::as_array).is_some())
    {
        LocalRefreshScope::Active
    } else {
        LocalRefreshScope::Full
    }
}

fn refresh_scope_for_event(event: &Event) -> LocalRefreshScope {
    if tag_value(event, "h").is_some() {
        LocalRefreshScope::Active
    } else {
        LocalRefreshScope::Full
    }
}

fn access_revoked(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Relay { status, .. } if *status == 401 || *status == 403
    )
}

fn duration_micros(duration: Duration) -> u64 {
    duration.as_micros().min(u128::from(u64::MAX)) as u64
}

struct LocalBuzzQueryEngine<'a> {
    database: &'a dyn NostrDatabase,
}

impl<'a> LocalBuzzQueryEngine<'a> {
    fn new(database: &'a dyn NostrDatabase) -> Self {
        Self { database }
    }

    async fn query(
        &self,
        filters: &[Value],
        identity_pubkey: &str,
        authoritative_ids: &Mutex<HashMap<String, BTreeSet<String>>>,
        authoritative_overlays: &Mutex<HashMap<String, Vec<Value>>>,
        revoked_queries: &Mutex<HashSet<String>>,
        visible_channels: &Mutex<Option<BTreeSet<String>>>,
    ) -> Result<Vec<Value>, String> {
        let whole_key = query_key(filters);
        if revoked_queries
            .lock()
            .ok()
            .is_some_and(|revoked| revoked.contains(&whole_key))
        {
            return Ok(Vec::new());
        }

        let authoritative = authoritative_ids
            .lock()
            .ok()
            .and_then(|snapshots| snapshots.get(&whole_key).cloned());
        let authoritative_overlays = authoritative_overlays
            .lock()
            .ok()
            .and_then(|snapshots| snapshots.get(&whole_key).cloned());
        let visible_channels = visible_channels.lock().ok().and_then(|value| value.clone());
        let restricted_channels = self.restricted_channels().await?;
        let mut result = BTreeMap::<String, Event>::new();
        for raw in filters {
            for event in self.query_one(raw, identity_pubkey).await? {
                if authoritative
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&event.id.to_hex()))
                    && channel_visibility_matches(
                        &event,
                        visible_channels.as_ref(),
                        &restricted_channels,
                    )
                {
                    result.insert(event.id.to_hex(), event);
                }
            }
        }
        let mut events = result.into_values().collect::<Vec<_>>();
        events.sort();

        if filters.len() == 1 && extension_flag(&filters[0], "top_level") {
            let channel = filters[0]
                .get("#h")
                .and_then(Value::as_array)
                .and_then(|channels| channels.first())
                .and_then(Value::as_str);
            if channel.is_some_and(|channel| {
                restricted_channels.contains(channel)
                    && visible_channels
                        .as_ref()
                        .is_some_and(|visible| !visible.contains(channel))
            }) {
                return Ok(Vec::new());
            }
            return self
                .channel_window_response(&filters[0], events, authoritative_overlays.as_deref())
                .await;
        }
        Ok(events
            .into_iter()
            .filter_map(|event| serde_json::to_value(event).ok())
            .collect())
    }

    async fn query_one(&self, raw: &Value, identity_pubkey: &str) -> Result<Vec<Event>, String> {
        validate_query_extensions(raw)?;
        let mut standard = raw.clone();
        if feed_is_activity(raw) {
            standard.as_object_mut().map(|object| object.remove("#p"));
        }
        let mut filter: Filter = serde_json::from_value(standard)
            .map_err(|error| format!("invalid local Nostr filter: {error}"))?;
        let requested_limit = filter.limit.unwrap_or(500).min(2_000);
        if extension_flag(raw, "top_level") {
            // The local database does not have Buzz's thread-metadata index;
            // fetch a bounded superset so quiet replies cannot consume the
            // row budget before the top-level predicate is applied.
            filter.limit = Some(2_000);
        }
        if raw.get("before_id").is_some() {
            filter.limit = Some(requested_limit.saturating_add(256).min(2_000));
        }
        let events = self
            .database
            .query(filter)
            .await
            .map_err(|error| format!("query local relay: {error}"))?
            .into_iter()
            .filter(event_not_expired)
            .filter(|event| buzz_core::filter::reader_authorized_for_event(event, identity_pubkey))
            .filter(|event| before_id_matches(raw, event))
            .filter(|event| feed_type_matches(raw, event))
            .filter(|event| !extension_flag(raw, "top_level") || top_level_matches(event))
            .take(requested_limit.saturating_add(1))
            .collect();
        Ok(events)
    }

    async fn restricted_channels(&self) -> Result<BTreeSet<String>, String> {
        let metadata = self
            .database
            .query(
                Filter::new()
                    .kind(Kind::Custom(
                        buzz_core::kind::KIND_NIP29_GROUP_METADATA as u16,
                    ))
                    .limit(2_000),
            )
            .await
            .map_err(|error| format!("query local channel visibility: {error}"))?;
        Ok(metadata
            .into_iter()
            .filter(event_not_expired)
            .filter(|event| {
                tag_value(event, "private").is_some()
                    || tag_value(event, "t").as_deref() == Some("dm")
            })
            .filter_map(|event| tag_value(&event, "d"))
            .collect())
    }

    async fn channel_window_response(
        &self,
        raw: &Value,
        mut rows: Vec<Event>,
        authoritative_overlays: Option<&[Value]>,
    ) -> Result<Vec<Value>, String> {
        let limit = raw
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 200) as usize;
        let has_more = rows.len() > limit;
        rows.truncate(limit);
        let next_cursor = has_more
            .then(|| {
                rows.last().map(|event| {
                    json!({
                        "created_at": event.created_at.as_secs(),
                        "id": event.id.to_hex(),
                    })
                })
            })
            .flatten();
        let channel = raw
            .get("#h")
            .and_then(Value::as_array)
            .and_then(|values| values.first())
            .and_then(Value::as_str)
            .unwrap_or_default();
        let cursor_suffix = match (
            raw.get("until").and_then(Value::as_u64),
            raw.get("before_id").and_then(Value::as_str),
        ) {
            (Some(until), Some(before_id)) => format!("{until}:{before_id}"),
            _ => "head".to_string(),
        };

        let mut output = rows
            .iter()
            .filter_map(|event| serde_json::to_value(event).ok())
            .collect::<Vec<_>>();
        if let Some(overlays) = authoritative_overlays {
            output.extend_from_slice(overlays);
            return Ok(output);
        }
        if extension_flag(raw, "include_summaries") {
            for row in &rows {
                if let Some(summary) = self.thread_summary(row).await? {
                    output.push(json!({
                        "id": format!("local-summary-{}", row.id.to_hex()),
                        "kind": KIND_THREAD_SUMMARY,
                        "pubkey": row.pubkey.to_hex(),
                        "created_at": row.created_at.as_secs(),
                        "content": summary,
                        "tags": [
                            ["e", row.id.to_hex()],
                            ["d", row.id.to_hex()],
                            ["h", channel],
                        ],
                    }));
                }
            }
        }
        output.push(json!({
            "id": format!("local-bounds-{}", query_key(std::slice::from_ref(raw))),
            "kind": KIND_WINDOW_BOUNDS,
            "pubkey": "local",
            "created_at": Timestamp::now().as_secs(),
            "content": json!({
                "has_more": has_more,
                "next_cursor": next_cursor,
            }).to_string(),
            "tags": [
                ["d", format!("{channel}:{cursor_suffix}")],
                ["h", channel],
            ],
        }));
        Ok(output)
    }

    async fn thread_summary(&self, root: &Event) -> Result<Option<String>, String> {
        let filter = Filter::new()
            .custom_tag(
                nostr::SingleLetterTag::lowercase(nostr::Alphabet::E),
                root.id.to_hex(),
            )
            .limit(2_000);
        let replies = self
            .database
            .query(filter)
            .await
            .map_err(|error| format!("query local thread summary: {error}"))?
            .into_iter()
            .filter(|event| {
                event.id != root.id
                    && event_not_expired(event)
                    && reply_root(event).as_deref() == Some(root.id.to_hex().as_str())
            })
            .collect::<Vec<_>>();
        if replies.is_empty() {
            return Ok(None);
        }
        let direct = replies
            .iter()
            .filter(|event| reply_parent(event).as_deref() == Some(root.id.to_hex().as_str()))
            .count();
        let last_reply_at = replies.iter().map(|event| event.created_at.as_secs()).max();
        let mut participants = Vec::new();
        let mut seen = HashSet::new();
        for reply in &replies {
            let pubkey = reply.pubkey.to_hex();
            if seen.insert(pubkey.clone()) {
                participants.push(pubkey);
            }
            if participants.len() == 10 {
                break;
            }
        }
        Ok(Some(
            json!({
                "reply_count": direct,
                "descendant_count": replies.len(),
                "last_reply_at": last_reply_at,
                "participants": participants,
            })
            .to_string(),
        ))
    }
}

fn extension_flag(raw: &Value, key: &str) -> bool {
    raw.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn validate_query_extensions(raw: &Value) -> Result<(), String> {
    let before_id = raw.get("before_id");
    let until = raw.get("until").and_then(Value::as_u64);
    match (before_id, until) {
        (None, _) => {}
        (Some(Value::String(before_id)), Some(_))
            if before_id.len() == 64 && before_id.bytes().all(|byte| byte.is_ascii_hexdigit()) => {}
        (Some(_), Some(_)) => {
            return Err("before_id must be a 64-hex event id".to_string());
        }
        _ => {
            return Err("before_id requires until, and top-level cursors require both".to_string());
        }
    }

    if extension_flag(raw, "top_level") {
        if before_id.is_some() != until.is_some() {
            return Err(
                "top_level cursor requires both until and before_id, or neither".to_string(),
            );
        }
        let valid_channel = raw
            .get("#h")
            .and_then(Value::as_array)
            .is_some_and(|channels| {
                channels.len() == 1 && channels[0].as_str().is_some_and(|value| !value.is_empty())
            });
        if !valid_channel {
            return Err("top_level requires exactly one #h channel".to_string());
        }
    }
    Ok(())
}

fn is_membership_scope(filters: &[Value], identity_pubkey: &str) -> bool {
    filters.iter().any(|raw| {
        raw.get("kinds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|kind| kind.as_u64() == Some(u64::from(buzz_core::kind::KIND_NIP29_GROUP_MEMBERS)))
            && raw
                .get("#p")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|pubkey| pubkey.eq_ignore_ascii_case(identity_pubkey))
    })
}

fn channel_visibility_matches(
    event: &Event,
    visible_channels: Option<&BTreeSet<String>>,
    restricted_channels: &BTreeSet<String>,
) -> bool {
    let Some(visible_channels) = visible_channels else {
        return true;
    };
    let Some(channel) = event_channel(event) else {
        return true;
    };
    !restricted_channels.contains(&channel) || visible_channels.contains(&channel)
}

fn event_channel(event: &Event) -> Option<String> {
    tag_value(event, "h").or_else(|| {
        matches!(
            u32::from(event.kind.as_u16()),
            buzz_core::kind::KIND_NIP29_GROUP_METADATA | buzz_core::kind::KIND_NIP29_GROUP_MEMBERS
        )
        .then(|| tag_value(event, "d"))
        .flatten()
    })
}

fn before_id_matches(raw: &Value, event: &Event) -> bool {
    let Some(before_id) = raw.get("before_id").and_then(Value::as_str) else {
        return true;
    };
    let Some(until) = raw.get("until").and_then(Value::as_u64) else {
        return false;
    };
    event.created_at.as_secs() < until
        || (event.created_at.as_secs() == until && event.id.to_hex().as_str() > before_id)
}

fn event_not_expired(event: &Event) -> bool {
    tag_value(event, "expiration")
        .and_then(|value| value.parse::<u64>().ok())
        .is_none_or(|expiration| expiration > Timestamp::now().as_secs())
}

fn top_level_matches(event: &Event) -> bool {
    reply_root(event).is_none() || tag_value(event, "broadcast").as_deref() == Some("1")
}

fn reply_root(event: &Event) -> Option<String> {
    buzz_core::nip10::parse_thread_markers(&event.tags)
        .resolve()
        .map(|(root, _)| root)
}

fn reply_parent(event: &Event) -> Option<String> {
    buzz_core::nip10::parse_thread_markers(&event.tags)
        .resolve()
        .map(|(_, parent)| parent)
}

fn tag_value(event: &Event, name: &str) -> Option<String> {
    event.tags.iter().find_map(|tag| {
        let parts = tag.as_slice();
        (parts.first().map(String::as_str) == Some(name))
            .then(|| parts.get(1).cloned())
            .flatten()
    })
}

fn feed_type_matches(raw: &Value, event: &Event) -> bool {
    let Some(types) = raw.get("feed_types").and_then(Value::as_array) else {
        return true;
    };
    let requested = types
        .iter()
        .filter_map(Value::as_str)
        .collect::<HashSet<_>>();
    if requested.is_empty() {
        return true;
    }
    let kind = u32::from(event.kind.as_u16());
    let mentions = [
        KIND_STREAM_MESSAGE,
        KIND_STREAM_MESSAGE_V2,
        KIND_TEXT_NOTE,
        KIND_FORUM_POST,
        KIND_FORUM_COMMENT,
        KIND_GIT_PULL_REQUEST,
        KIND_GIT_PR_UPDATE,
        KIND_GIT_ISSUE,
        KIND_GIT_STATUS_OPEN,
        KIND_GIT_STATUS_MERGED,
        KIND_GIT_STATUS_CLOSED,
        KIND_GIT_STATUS_DRAFT,
    ];
    let needs_action = [KIND_WORKFLOW_APPROVAL_REQUESTED, KIND_STREAM_REMINDER];
    let activity = [
        KIND_STREAM_MESSAGE,
        KIND_STREAM_MESSAGE_V2,
        KIND_FORUM_POST,
        KIND_JOB_REQUEST,
        KIND_JOB_PROGRESS,
        KIND_JOB_RESULT,
    ];
    (requested.contains("mentions") && mentions.contains(&kind))
        || (requested.contains("needs_action") && needs_action.contains(&kind))
        || ((requested.contains("activity") || requested.contains("agent_activity"))
            && activity.contains(&kind))
}

fn feed_is_activity(raw: &Value) -> bool {
    raw.get("feed_types")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|feed_type| matches!(feed_type, "activity" | "agent_activity"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::{EventBuilder, Keys, Tag};
    use std::sync::atomic::AtomicUsize;
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn fake_query_server(
        response_body: String,
        delay: Duration,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        fake_http_server(response_body, "200 OK", delay).await
    }

    async fn fake_http_server(
        response_body: String,
        status: &'static str,
        delay: Duration,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let requests = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let server_requests = requests.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = server_requests.clone();
                let response_body = response_body.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 64 * 1024];
                    let _ = stream.read(&mut buffer).await;
                    requests.fetch_add(1, Ordering::Relaxed);
                    tokio::time::sleep(delay).await;
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        response_body.len(),
                        response_body
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        (format!("http://{address}"), requests, task)
    }

    async fn fake_concurrency_server(
        delay: Duration,
    ) -> (
        String,
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        let requests = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let task_requests = requests.clone();
        let task_active = active.clone();
        let task_peak = peak.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = task_requests.clone();
                let active = task_active.clone();
                let peak = task_peak.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 64 * 1024];
                    let _ = stream.read(&mut buffer).await;
                    requests.fetch_add(1, Ordering::Relaxed);
                    let current = active.fetch_add(1, Ordering::Relaxed) + 1;
                    peak.fetch_max(current, Ordering::Relaxed);
                    tokio::time::sleep(delay).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                        )
                        .await;
                    active.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        (format!("http://{address}"), requests, peak, task)
    }

    async fn fake_ordered_server(
        delay: Duration,
        order: Arc<AtomicUsize>,
    ) -> (
        String,
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        let requests = Arc::new(AtomicUsize::new(0));
        let first_rank = Arc::new(AtomicUsize::new(usize::MAX));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let task_requests = requests.clone();
        let task_first_rank = first_rank.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = task_requests.clone();
                let first_rank = task_first_rank.clone();
                let order = order.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 64 * 1024];
                    let _ = stream.read(&mut buffer).await;
                    requests.fetch_add(1, Ordering::Relaxed);
                    let rank = order.fetch_add(1, Ordering::Relaxed);
                    let _ = first_rank.compare_exchange(
                        usize::MAX,
                        rank,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                    tokio::time::sleep(delay).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                        )
                        .await;
                });
            }
        });
        (format!("http://{address}"), requests, first_rank, task)
    }

    fn upstream_client(url: String, keys: &Keys) -> BuzzClient {
        let identity =
            buzz_client::BuzzIdentity::parse(&keys.secret_key().to_secret_hex(), None).unwrap();
        BuzzClient::new(buzz_client::BuzzClientConfig::new(url), identity).unwrap()
    }

    fn event(keys: &Keys, created_at: u64, content: &str, tags: Vec<Tag>) -> Event {
        EventBuilder::new(Kind::Custom(KIND_STREAM_MESSAGE as u16), content)
            .tags(tags)
            .custom_created_at(Timestamp::from(created_at))
            .sign_with_keys(keys)
            .unwrap()
    }

    async fn runtime() -> (LocalRelayRuntime, TempDir) {
        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://relay.example",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        (runtime, temp)
    }

    #[test]
    fn cached_thread_classification_matches_relay_for_direct_replies_and_root_only_tags() {
        let keys = Keys::generate();
        let id = "a".repeat(64);
        for (marker, expected_root) in [("reply", Some(id.clone())), ("root", None)] {
            let event = EventBuilder::new(Kind::Custom(9), "body")
                .tag(Tag::parse(["e", &id, "", marker]).unwrap())
                .sign_with_keys(&keys)
                .unwrap();
            assert_eq!(reply_root(&event), expected_root);
            assert_eq!(reply_parent(&event), expected_root);
            assert_eq!(top_level_matches(&event), expected_root.is_none());
        }
    }

    #[test]
    fn namespaces_isolate_relay_and_identity() {
        let a = namespace_key("https://one.example/", "aa");
        assert_eq!(a, namespace_key("HTTPS://ONE.EXAMPLE", "AA"));
        assert_ne!(a, namespace_key("https://two.example", "aa"));
        assert_ne!(a, namespace_key("https://one.example", "bb"));
    }

    #[test]
    fn query_shape_is_diagnostic_without_logging_filter_values() {
        let shape = query_shape(&[json!({
            "kinds": [KIND_STREAM_MESSAGE, KIND_REACTION],
            "#h": ["private-channel-id"],
            "search": "private search text",
            "top_level": true,
        })]);

        assert!(shape.contains(&format!("{KIND_STREAM_MESSAGE}")));
        assert!(shape.contains(&format!("{KIND_REACTION}")));
        assert!(shape.contains("fields=#h,search,top_level"));
        assert!(!shape.contains("private-channel-id"));
        assert!(!shape.contains("private search text"));
    }

    #[test]
    fn background_filter_fetches_complete_channel_event_families() {
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let filter = background_channel_filter(channel, Some(42));
        let kinds = filter["kinds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_u64)
            .collect::<BTreeSet<_>>();

        assert_eq!(filter["#h"], json!([channel]));
        assert_eq!(filter["limit"], json!(BACKGROUND_BACKFILL_PAGE_SIZE));
        assert_eq!(filter["until"], json!(42));
        for kind in [
            KIND_STREAM_MESSAGE,
            KIND_STREAM_MESSAGE_V2,
            KIND_STREAM_MESSAGE_EDIT,
            KIND_REACTION,
            KIND_DELETION,
            KIND_NIP29_DELETE_EVENT,
            KIND_STREAM_MESSAGE_DIFF,
            KIND_FORUM_POST,
            KIND_FORUM_COMMENT,
            KIND_SYSTEM_MESSAGE,
            KIND_HUDDLE_STARTED,
        ] {
            assert!(kinds.contains(&u64::from(kind)));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn database_directory_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (runtime, _temp) = runtime().await;
        let mode = std::fs::metadata(runtime.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
        let log_mode = std::fs::metadata(runtime.path().join("relay.log"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(log_mode, 0o600);
    }

    #[tokio::test]
    async fn events_persist_across_runtime_reopen() {
        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let event = event(&keys, 10, "persisted", Vec::new());
        {
            let runtime = LocalRelayRuntime::open(
                temp.path(),
                "https://relay.example",
                &keys.public_key().to_hex(),
            )
            .unwrap();
            runtime.save_upstream_event(&event).await.unwrap();
            runtime.shutdown();
        }
        let runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://relay.example",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        let values = runtime
            .query_values(&[json!({"ids": [event.id.to_hex()]})])
            .await
            .unwrap();
        assert_eq!(values.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn composite_cursor_uses_server_id_tiebreak_order() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let mut events = (0..4)
            .map(|index| event(&keys, 20, &format!("tie-{index}"), Vec::new()))
            .collect::<Vec<_>>();
        events.sort();
        for event in &events {
            runtime.save_upstream_event(event).await.unwrap();
        }
        let values = runtime
            .query_values(&[json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "until": 20,
                "before_id": events[1].id.to_hex(),
                "limit": 10,
            })])
            .await
            .unwrap();
        let ids = values
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.get("id").and_then(Value::as_str))
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            events[2..]
                .iter()
                .map(|event| event.id.to_hex())
                .collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn channel_window_excludes_quiet_replies_and_emits_bounds() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let root = event(&keys, 20, "root", vec![Tag::parse(["h", channel]).unwrap()]);
        let quiet = event(
            &keys,
            21,
            "quiet",
            vec![
                Tag::parse(["h", channel]).unwrap(),
                Tag::parse(["e", &root.id.to_hex(), "", "root"]).unwrap(),
                Tag::parse(["e", &root.id.to_hex(), "", "reply"]).unwrap(),
            ],
        );
        for event in [&root, &quiet] {
            runtime.save_upstream_event(event).await.unwrap();
        }
        let values = runtime
            .query_values(&[json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "#h": [channel],
                "limit": 50,
                "top_level": true,
                "include_summaries": true,
            })])
            .await
            .unwrap();
        let values = values.as_array().unwrap();
        assert!(values.iter().any(|value| value["id"] == root.id.to_hex()));
        assert!(!values.iter().any(|value| value["id"] == quiet.id.to_hex()));
        assert_eq!(
            values
                .iter()
                .filter(|value| value["kind"] == KIND_WINDOW_BOUNDS)
                .count(),
            1
        );
        let summary = values
            .iter()
            .find(|value| value["kind"] == KIND_THREAD_SUMMARY)
            .unwrap();
        let content: Value = serde_json::from_str(summary["content"].as_str().unwrap()).unwrap();
        assert_eq!(content["reply_count"], 1);
        assert_eq!(content["descendant_count"], 1);
        assert_eq!(content["last_reply_at"], 21);
        assert_eq!(content["participants"], json!([keys.public_key().to_hex()]));
    }

    #[tokio::test]
    async fn channel_window_rejects_half_or_malformed_composite_cursors() {
        let (runtime, _temp) = runtime().await;
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        for filter in [
            json!({"#h": [channel], "top_level": true, "until": 20}),
            json!({"#h": [channel], "top_level": true, "before_id": "aa"}),
            json!({"#h": [channel], "top_level": true, "until": 20, "before_id": "zz".repeat(32)}),
            json!({"top_level": true}),
        ] {
            assert!(runtime.query_values(&[filter]).await.is_err());
        }
    }

    #[tokio::test]
    async fn invalid_signatures_are_not_persisted() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let mut value = serde_json::to_value(event(&keys, 10, "valid", Vec::new())).unwrap();
        value["content"] = json!("tampered");
        let invalid: Event = serde_json::from_value(value).unwrap();
        assert!(runtime.save_upstream_event(&invalid).await.is_err());
    }

    #[tokio::test]
    async fn lmdb_applies_deletion_expiration_and_replaceable_semantics() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let replaced = EventBuilder::new(Kind::Metadata, r#"{"name":"old"}"#)
            .custom_created_at(Timestamp::from(10))
            .sign_with_keys(&keys)
            .unwrap();
        let replacement = EventBuilder::new(Kind::Metadata, r#"{"name":"new"}"#)
            .custom_created_at(Timestamp::from(20))
            .sign_with_keys(&keys)
            .unwrap();
        runtime.save_upstream_event(&replaced).await.unwrap();
        runtime.save_upstream_event(&replacement).await.unwrap();
        let metadata = runtime
            .query_values(&[json!({
                "kinds": [Kind::Metadata.as_u16()],
                "authors": [keys.public_key().to_hex()],
            })])
            .await
            .unwrap();
        assert_eq!(metadata.as_array().unwrap().len(), 1);
        assert_eq!(
            metadata.as_array().unwrap()[0]["id"],
            replacement.id.to_hex()
        );

        let target = event(&keys, 30, "delete me", Vec::new());
        let deletion = EventBuilder::new(Kind::EventDeletion, "")
            .tags([Tag::parse(["e", &target.id.to_hex()]).unwrap()])
            .custom_created_at(Timestamp::from(31))
            .sign_with_keys(&keys)
            .unwrap();
        runtime.save_upstream_event(&target).await.unwrap();
        runtime.save_upstream_event(&deletion).await.unwrap();
        assert!(runtime
            .query_values(&[json!({"ids": [target.id.to_hex()]})])
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());

        let expired = EventBuilder::new(Kind::TextNote, "expired")
            .tags([Tag::parse(["expiration", "1"]).unwrap()])
            .custom_created_at(Timestamp::from(1))
            .sign_with_keys(&keys)
            .unwrap();
        runtime.save_upstream_event(&expired).await.unwrap();
        assert!(runtime
            .query_values(&[json!({"ids": [expired.id.to_hex()]})])
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn duplicate_live_backfill_and_write_events_are_visible_once() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let event = event(&keys, 10, "deduplicated", Vec::new());
        assert!(runtime.save_upstream_event(&event).await.unwrap());
        assert!(!runtime.save_upstream_event(&event).await.unwrap());
        let values = runtime
            .query_values(&[json!({"ids": [event.id.to_hex()]})])
            .await
            .unwrap();
        assert_eq!(values.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reconnect_overlap_converges_without_missing_or_duplicate_visible_events() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let events = (10..=12)
            .map(|created_at| {
                event(
                    &keys,
                    created_at,
                    &format!("event {created_at}"),
                    vec![Tag::parse(["h", channel]).unwrap()],
                )
            })
            .collect::<Vec<_>>();

        // Live starts first, HTTP backfill overlaps it, and the reconnect REQ
        // uses the inclusive high-water mark. LMDB event IDs collapse all
        // three delivery paths while preserving the gap event.
        for event in [&events[1], &events[0], &events[1], &events[1], &events[2]] {
            runtime.save_upstream_event(event).await.unwrap();
        }

        let values = runtime
            .query_values(&[json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "#h": [channel],
            })])
            .await
            .unwrap();
        let ids = values
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            events
                .iter()
                .rev()
                .map(|event| event.id.to_hex())
                .collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn write_policy_forwards_before_local_acceptance_and_storage() {
        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let stored = event(&keys, 10, "write through", Vec::new());
        let response = json!({
            "event_id": stored.id.to_hex(),
            "accepted": true,
            "message": "stored upstream",
        })
        .to_string();
        let (url, requests, server) = fake_query_server(response, Duration::from_millis(10)).await;
        let runtime = Arc::new(
            LocalRelayRuntime::open(temp.path(), &url, &keys.public_key().to_hex()).unwrap(),
        );
        runtime.set_upstream_client(upstream_client(url, &keys));

        let acknowledgement = runtime.submit_event(&stored).await.unwrap();
        let duplicate_acknowledgement = runtime.submit_event(&stored).await.unwrap();

        assert_eq!(acknowledgement["accepted"], true);
        assert_eq!(duplicate_acknowledgement["accepted"], true);
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        let values = runtime
            .query_values(&[json!({"ids": [stored.id.to_hex()]})])
            .await
            .unwrap();
        assert_eq!(values.as_array().unwrap().len(), 1);
        server.abort();
    }

    #[tokio::test]
    async fn upstream_rejection_never_enters_local_storage() {
        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let rejected = event(&keys, 10, "rejected", Vec::new());
        let response = json!({
            "event_id": rejected.id.to_hex(),
            "accepted": false,
            "message": "workspace is read-only",
        })
        .to_string();
        let (url, requests, server) = fake_query_server(response, Duration::from_millis(10)).await;
        let runtime = Arc::new(
            LocalRelayRuntime::open(temp.path(), &url, &keys.public_key().to_hex()).unwrap(),
        );
        runtime.set_upstream_client(upstream_client(url, &keys));

        let error = runtime.submit_event(&rejected).await.unwrap_err();

        assert!(error.contains("workspace is read-only"));
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        let values = runtime
            .query_values(&[json!({"ids": [rejected.id.to_hex()]})])
            .await
            .unwrap();
        assert!(values.as_array().unwrap().is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn ephemeral_events_are_broadcast_without_persistence() {
        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://relay.example",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        let ephemeral = EventBuilder::new(Kind::Custom(20_001), "typing")
            .sign_with_keys(&keys)
            .unwrap();
        runtime.relay.notify_event(ephemeral.clone());
        runtime.shutdown();
        drop(runtime);
        let runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://relay.example",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        let values = runtime
            .query_values(&[json!({"ids": [ephemeral.id.to_hex()]})])
            .await
            .unwrap();
        assert!(values.as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn authoritative_empty_snapshot_hides_revoked_scope() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let event = event(&keys, 10, "formerly visible", Vec::new());
        runtime.save_upstream_event(&event).await.unwrap();
        let filters = vec![json!({"ids": [event.id.to_hex()]})];
        assert_eq!(
            runtime
                .query_values(&filters)
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        runtime
            .authoritative_ids
            .lock()
            .unwrap()
            .insert(query_key(&filters), BTreeSet::new());
        assert!(runtime
            .query_values(&filters)
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn revoked_membership_response_hides_private_channel_projection() {
        let temp = TempDir::new().unwrap();
        let reader = Keys::generate();
        let author = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let runtime = Arc::new(
            LocalRelayRuntime::open(
                temp.path(),
                "https://relay.example",
                &reader.public_key().to_hex(),
            )
            .unwrap(),
        );
        let metadata = EventBuilder::new(
            Kind::Custom(buzz_core::kind::KIND_NIP29_GROUP_METADATA as u16),
            "",
        )
        .tags([
            Tag::parse(["d", channel]).unwrap(),
            Tag::parse(["private", "1"]).unwrap(),
        ])
        .sign_with_keys(&author)
        .unwrap();
        let message = event(
            &author,
            10,
            "private",
            vec![Tag::parse(["h", channel]).unwrap()],
        );
        runtime.save_upstream_event(&metadata).await.unwrap();
        runtime.save_upstream_event(&message).await.unwrap();
        *runtime.visible_channels.lock().unwrap() = Some(BTreeSet::from([channel.to_string()]));
        let message_filter = vec![json!({"ids": [message.id.to_hex()]})];
        assert_eq!(
            runtime
                .query_values(&message_filter)
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let (url, _requests, server) = fake_http_server(
            json!({"error": "membership revoked"}).to_string(),
            "403 Forbidden",
            Duration::from_millis(10),
        )
        .await;
        let membership_filter = vec![json!({
            "kinds": [buzz_core::kind::KIND_NIP29_GROUP_MEMBERS],
            "#p": [reader.public_key().to_hex()],
        })];
        runtime.schedule_revalidation(upstream_client(url, &reader), membership_filter);
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(runtime
            .query_values(&message_filter)
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn local_visibility_enforces_private_channel_and_recipient_rules() {
        let (runtime, _temp) = runtime().await;
        let owner = Keys::generate();
        let other = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let metadata = EventBuilder::new(
            Kind::Custom(buzz_core::kind::KIND_NIP29_GROUP_METADATA as u16),
            "",
        )
        .tags([
            Tag::parse(["d", channel]).unwrap(),
            Tag::parse(["private", "1"]).unwrap(),
        ])
        .sign_with_keys(&owner)
        .unwrap();
        let private_message = event(
            &owner,
            10,
            "private",
            vec![Tag::parse(["h", channel]).unwrap()],
        );
        let other_snapshot =
            EventBuilder::new(Kind::Custom(buzz_core::kind::KIND_DM_VISIBILITY as u16), "")
                .tags([Tag::parse(["p", &other.public_key().to_hex()]).unwrap()])
                .sign_with_keys(&owner)
                .unwrap();
        for event in [&metadata, &private_message, &other_snapshot] {
            runtime.save_upstream_event(event).await.unwrap();
        }

        *runtime.visible_channels.lock().unwrap() = Some(BTreeSet::new());
        assert!(runtime
            .query_values(&[json!({"ids": [private_message.id.to_hex()]})])
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        runtime
            .visible_channels
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .insert(channel.to_string());
        assert_eq!(
            runtime
                .query_values(&[json!({"ids": [private_message.id.to_hex()]})])
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(runtime
            .query_values(&[json!({"ids": [other_snapshot.id.to_hex()]})])
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn cold_cache_populates_and_notifies_without_navigation() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let remote_event = event(&keys, 42, "arrived in background", Vec::new());
        let body = serde_json::to_string(&vec![remote_event.clone()]).unwrap();
        let (url, requests, server) = fake_query_server(body, Duration::from_millis(10)).await;
        let client = upstream_client(url, &keys);
        let filters = vec![json!({"ids": [remote_event.id.to_hex()]})];
        assert!(runtime
            .query_values(&filters)
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        let mut notifications = runtime.subscribe();
        runtime.schedule_revalidation(client, filters.clone());
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if matches!(
                    notifications.recv().await,
                    Ok(LocalRelayEvent::Stored { count: 1, .. })
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        assert_eq!(
            runtime
                .query_values(&filters)
                .await
                .unwrap()
                .as_array()
                .unwrap()[0]["id"],
            remote_event.id.to_hex()
        );
        server.abort();
    }

    #[tokio::test]
    async fn background_sync_warms_joined_channel_without_navigation() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let remote_event = event(
            &keys,
            42,
            "prefetched",
            vec![Tag::parse(["h", channel]).unwrap()],
        );
        let body = serde_json::to_string(&vec![remote_event.clone()]).unwrap();
        let (url, requests, server) = fake_query_server(body, Duration::from_millis(10)).await;
        runtime.set_upstream_client(upstream_client(url, &keys));
        let mut notifications = runtime.subscribe();

        runtime.schedule_background_sync([channel.to_string()]);

        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if matches!(
                    notifications.recv().await,
                    Ok(LocalRelayEvent::Stored {
                        count: 1,
                        scope: LocalRefreshScope::Passive,
                    })
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();

        let values = runtime
            .query_values(&[json!({"ids": [remote_event.id.to_hex()]})])
            .await
            .unwrap();
        assert_eq!(values.as_array().unwrap().len(), 1);
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        assert!(runtime
            .background_completed
            .lock()
            .unwrap()
            .contains(channel));

        runtime.schedule_background_sync([channel.to_string()]);
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        server.abort();
    }

    #[tokio::test]
    async fn revalidated_window_reuses_authoritative_overlay_ids_and_ordering() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let root = event(&keys, 42, "root", vec![Tag::parse(["h", channel]).unwrap()]);
        let summary = EventBuilder::new(Kind::Custom(KIND_THREAD_SUMMARY as u16), "{}")
            .tags([
                Tag::parse(["e", &root.id.to_hex()]).unwrap(),
                Tag::parse(["d", &root.id.to_hex()]).unwrap(),
                Tag::parse(["h", channel]).unwrap(),
            ])
            .sign_with_keys(&keys)
            .unwrap();
        let bounds = EventBuilder::new(Kind::Custom(KIND_WINDOW_BOUNDS as u16), "{}")
            .tags([
                Tag::parse(["d", &format!("{channel}:head")]).unwrap(),
                Tag::parse(["h", channel]).unwrap(),
            ])
            .sign_with_keys(&keys)
            .unwrap();
        let body =
            serde_json::to_string(&vec![root.clone(), summary.clone(), bounds.clone()]).unwrap();
        let (url, _requests, server) = fake_query_server(body, Duration::from_millis(10)).await;
        let filter = json!({
            "kinds": [KIND_STREAM_MESSAGE],
            "#h": [channel],
            "top_level": true,
            "include_summaries": true,
            "limit": 20,
        });

        let mut notifications = runtime.subscribe();
        runtime.schedule_revalidation(upstream_client(url, &keys), vec![filter.clone()]);
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if matches!(
                    notifications.recv().await,
                    Ok(LocalRelayEvent::Stored { .. })
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        let values = runtime.query_values(&[filter]).await.unwrap();
        let ids = values
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();

        assert_eq!(
            ids,
            vec![root.id.to_hex(), summary.id.to_hex(), bounds.id.to_hex(),]
        );
        assert!(ids.iter().all(|id| !id.starts_with("local-")));
        server.abort();
    }

    #[tokio::test]
    async fn equivalent_resigned_window_overlays_do_not_trigger_refresh_loop() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let root = event(&keys, 42, "root", vec![Tag::parse(["h", channel]).unwrap()]);
        let overlay_pair = |created_at| {
            let summary = EventBuilder::new(Kind::Custom(KIND_THREAD_SUMMARY as u16), "{}")
                .tags([
                    Tag::parse(["e", &root.id.to_hex()]).unwrap(),
                    Tag::parse(["d", &root.id.to_hex()]).unwrap(),
                    Tag::parse(["h", channel]).unwrap(),
                ])
                .custom_created_at(Timestamp::from(created_at))
                .sign_with_keys(&keys)
                .unwrap();
            let bounds = EventBuilder::new(Kind::Custom(KIND_WINDOW_BOUNDS as u16), "{}")
                .tags([
                    Tag::parse(["d", &format!("{channel}:head")]).unwrap(),
                    Tag::parse(["h", channel]).unwrap(),
                ])
                .custom_created_at(Timestamp::from(created_at))
                .sign_with_keys(&keys)
                .unwrap();
            (summary, bounds)
        };
        let (first_summary, first_bounds) = overlay_pair(100);
        let (second_summary, second_bounds) = overlay_pair(101);
        assert_ne!(first_summary.id, second_summary.id);
        assert_ne!(first_bounds.id, second_bounds.id);
        let first_body = serde_json::to_string(&vec![
            root.clone(),
            first_summary.clone(),
            first_bounds.clone(),
        ])
        .unwrap();
        let second_body = serde_json::to_string(&vec![
            root.clone(),
            second_summary.clone(),
            second_bounds.clone(),
        ])
        .unwrap();
        let (first_url, _, first_server) =
            fake_query_server(first_body, Duration::from_millis(10)).await;
        let (second_url, _, second_server) =
            fake_query_server(second_body, Duration::from_millis(10)).await;
        let filter = json!({
            "kinds": [KIND_STREAM_MESSAGE],
            "#h": [channel],
            "top_level": true,
            "include_summaries": true,
            "limit": 20,
        });
        let mut notifications = runtime.subscribe();

        runtime.schedule_revalidation(upstream_client(first_url, &keys), vec![filter.clone()]);
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if matches!(
                    notifications.recv().await,
                    Ok(LocalRelayEvent::Stored { .. })
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        runtime.last_started.lock().unwrap().insert(
            query_key(std::slice::from_ref(&filter)),
            Instant::now().checked_sub(DEMAND_SYNC_INTERVAL).unwrap(),
        );
        while notifications.try_recv().is_ok() {}

        runtime.schedule_revalidation(upstream_client(second_url, &keys), vec![filter]);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            std::iter::from_fn(|| notifications.try_recv().ok())
                .all(|event| !matches!(event, LocalRelayEvent::Stored { .. })),
            "equivalent re-signed overlays must not request another refresh"
        );
        assert_eq!(runtime.status(), SyncStatus::Online);

        let overlay_ids = [
            first_summary.id.to_hex(),
            first_bounds.id.to_hex(),
            second_summary.id.to_hex(),
            second_bounds.id.to_hex(),
        ];
        assert!(runtime
            .query_values(&[json!({"ids": overlay_ids})])
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        first_server.abort();
        second_server.abort();
    }

    #[tokio::test]
    async fn identical_revalidations_are_coalesced_and_throttled() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let (url, requests, server) =
            fake_query_server("[]".to_string(), Duration::from_millis(50)).await;
        let client = upstream_client(url, &keys);
        let filters = vec![json!({"kinds": [KIND_STREAM_MESSAGE], "limit": 10})];
        runtime.schedule_revalidation(client.clone(), filters.clone());
        tokio::task::yield_now().await;
        assert_eq!(runtime.status(), SyncStatus::Syncing);
        runtime.schedule_revalidation(client.clone(), filters.clone());
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        assert_eq!(runtime.status(), SyncStatus::Online);
        runtime.schedule_revalidation(client.clone(), filters.clone());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(requests.load(Ordering::Relaxed), 1);
        runtime.last_started.lock().unwrap().insert(
            query_key(&filters),
            Instant::now().checked_sub(DEMAND_SYNC_INTERVAL).unwrap(),
        );
        runtime.schedule_revalidation(client, filters);
        tokio::task::yield_now().await;
        assert_eq!(runtime.status(), SyncStatus::Syncing);
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        assert_eq!(runtime.status(), SyncStatus::Online);
        server.abort();
    }

    #[tokio::test]
    async fn demand_sync_respects_global_upstream_concurrency_limit() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let (url, requests, peak, server) =
            fake_concurrency_server(Duration::from_millis(50)).await;
        let client = upstream_client(url, &keys);

        for since in 0..12 {
            runtime.schedule_revalidation(
                client.clone(),
                vec![json!({
                    "kinds": [KIND_STREAM_MESSAGE],
                    "since": since,
                    "limit": 10,
                })],
            );
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(requests.load(Ordering::Relaxed), 12);
        assert_eq!(peak.load(Ordering::Relaxed), UPSTREAM_SYNC_CONCURRENCY);
        assert_eq!(runtime.status(), SyncStatus::Online);
        server.abort();
    }

    #[tokio::test]
    async fn demand_sync_prioritizes_active_channel_queries() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let order = Arc::new(AtomicUsize::new(0));
        let (slow_url, slow_requests, _, slow_server) =
            fake_ordered_server(Duration::from_millis(100), order.clone()).await;
        let (normal_url, _, normal_rank, normal_server) =
            fake_ordered_server(Duration::from_millis(10), order.clone()).await;
        let (active_url, _, active_rank, active_server) =
            fake_ordered_server(Duration::from_millis(10), order).await;
        let slow_client = upstream_client(slow_url, &keys);

        for since in 0..UPSTREAM_SYNC_CONCURRENCY {
            runtime.schedule_revalidation(
                slow_client.clone(),
                vec![json!({
                    "kinds": [KIND_STREAM_MESSAGE],
                    "since": since,
                    "limit": 10,
                })],
            );
        }
        tokio::time::timeout(Duration::from_secs(1), async {
            while slow_requests.load(Ordering::Relaxed) < UPSTREAM_SYNC_CONCURRENCY {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        runtime.schedule_revalidation(
            upstream_client(normal_url, &keys),
            vec![json!({"kinds": [KIND_TEXT_NOTE], "limit": 10})],
        );
        runtime.schedule_revalidation(
            upstream_client(active_url, &keys),
            vec![json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "#h": ["active-channel"],
                "limit": 10,
            })],
        );

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            active_rank.load(Ordering::Relaxed) < normal_rank.load(Ordering::Relaxed),
            "active-channel demand should be dispatched before queued general demand"
        );
        slow_server.abort();
        normal_server.abort();
        active_server.abort();
    }

    #[tokio::test]
    async fn partial_upstream_failure_is_degraded_instead_of_offline() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let (success_url, _, success_server) =
            fake_query_server("[]".to_string(), Duration::from_millis(10)).await;
        let (failure_url, _, failure_server) = fake_http_server(
            json!({"message": "temporary failure"}).to_string(),
            "500 Internal Server Error",
            Duration::from_millis(30),
        )
        .await;
        let mut notifications = runtime.subscribe();

        runtime.schedule_revalidation(
            upstream_client(success_url.clone(), &keys),
            vec![json!({"kinds": [KIND_STREAM_MESSAGE], "limit": 10})],
        );
        runtime.schedule_revalidation(
            upstream_client(failure_url, &keys),
            vec![json!({"kinds": [KIND_REACTION], "limit": 10})],
        );

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(runtime.status(), SyncStatus::Degraded);
        let warning = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Ok(LocalRelayEvent::Warning(warning)) = notifications.recv().await {
                    break warning;
                }
            }
        })
        .await
        .unwrap();
        assert!(warning.contains("HTTP 500"));

        runtime.schedule_revalidation(
            upstream_client(success_url, &keys),
            vec![json!({"kinds": [KIND_TEXT_NOTE], "limit": 10})],
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(runtime.status(), SyncStatus::Online);
        success_server.abort();
        failure_server.abort();
    }

    #[tokio::test]
    async fn entirely_failed_sync_pass_is_offline() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        let keys = Keys::generate();
        let (url, _, server) = fake_http_server(
            json!({"message": "temporary failure"}).to_string(),
            "500 Internal Server Error",
            Duration::from_millis(10),
        )
        .await;

        runtime.schedule_revalidation(
            upstream_client(url, &keys),
            vec![json!({"kinds": [KIND_STREAM_MESSAGE], "limit": 10})],
        );

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(runtime.status(), SyncStatus::Offline);
        server.abort();
    }

    #[tokio::test]
    async fn search_and_feed_results_update_after_event_storage() {
        let (runtime, _temp) = runtime().await;
        let keys = Keys::generate();
        let reader = runtime.identity_pubkey.clone();
        let search_filter = json!({
            "kinds": [KIND_STREAM_MESSAGE],
            "search": "converged",
        });
        let activity_filter = json!({
            "#p": [reader],
            "feed_types": ["activity"],
            "limit": 50,
        });
        assert!(runtime
            .query_values(std::slice::from_ref(&search_filter))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        let stored = event(&keys, 99, "now converged", Vec::new());
        runtime.save_upstream_event(&stored).await.unwrap();
        assert_eq!(
            runtime
                .query_values(&[search_filter])
                .await
                .unwrap()
                .as_array()
                .unwrap()[0]["id"],
            stored.id.to_hex()
        );
        assert_eq!(
            runtime
                .query_values(&[activity_filter])
                .await
                .unwrap()
                .as_array()
                .unwrap()[0]["id"],
            stored.id.to_hex()
        );
    }

    #[test]
    fn initialization_failure_preserves_existing_data_for_direct_fallback() {
        let temp = TempDir::new().unwrap();
        let root_file = temp.path().join("not-a-directory");
        std::fs::write(&root_file, b"preserve me").unwrap();
        let keys = Keys::generate();
        assert!(LocalRelayRuntime::open(
            &root_file,
            "https://relay.example",
            &keys.public_key().to_hex()
        )
        .is_err());
        assert_eq!(std::fs::read(&root_file).unwrap(), b"preserve me");
    }

    #[tokio::test]
    async fn shutdown_terminates_the_in_process_connection_task() {
        let (runtime, _temp) = runtime().await;
        assert!(runtime.connection_task.lock().unwrap().is_some());
        runtime.shutdown();
        assert!(runtime.connection_task.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn shutdown_terminates_the_sync_coordinator() {
        let (runtime, _temp) = runtime().await;
        let runtime = Arc::new(runtime);
        runtime.register_sync_demand(vec![json!({
            "kinds": [KIND_STREAM_MESSAGE],
            "limit": 10,
        })]);
        tokio::task::yield_now().await;
        assert!(runtime.sync_coordinator_task.lock().unwrap().is_some());

        runtime.shutdown();

        assert!(runtime.sync_coordinator_task.lock().unwrap().is_none());
    }

    #[test]
    fn embedded_runtime_uses_duplex_transport_and_never_runs_a_listener() {
        let source = include_str!("local_relay.rs");
        let production = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        assert!(production.contains("tokio::io::duplex"));
        assert!(production.contains("take_connection"));
        assert!(!production.contains(".run().await"));
        assert!(!production.contains("TcpListener::bind"));
    }

    #[test]
    fn fixture_manifest_covers_every_tui_read_family_and_extension() {
        let manifest: Value =
            serde_json::from_str(include_str!("../tests/fixtures/local_relay/surfaces.json"))
                .unwrap();
        let names = manifest["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|surface| surface["name"].as_str())
            .collect::<BTreeSet<_>>();
        for required in [
            "workspace_channels",
            "channel_membership",
            "messages",
            "threads",
            "feeds",
            "reactions",
            "reminders",
            "profiles",
            "moderation",
            "read_state",
            "channel_preferences",
            "channel_sections",
            "search",
            "git_repositories",
            "git_issues",
            "git_patches",
            "git_pull_requests",
            "workflows",
            "agents",
            "agent_metrics",
            "notes",
            "memory",
            "direct_messages",
            "relay_members",
        ] {
            assert!(
                names.contains(required),
                "missing fixture family {required}"
            );
        }
        let extensions = manifest["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            extensions,
            BTreeSet::from([
                "before_id",
                "feed_types",
                "include_summaries",
                "search",
                "top_level",
            ])
        );
    }

    #[tokio::test]
    async fn representative_standard_filter_fixtures_return_expected_ids() {
        let (runtime, _temp) = runtime().await;
        let author = Keys::generate();
        let reader = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let message = event(
            &author,
            10,
            "fixture message searchable",
            vec![
                Tag::parse(["h", channel]).unwrap(),
                Tag::parse(["p", &reader.public_key().to_hex()]).unwrap(),
            ],
        );
        let reaction = EventBuilder::new(Kind::Custom(buzz_core::kind::KIND_REACTION as u16), "+")
            .tags([Tag::parse(["e", &message.id.to_hex()]).unwrap()])
            .custom_created_at(Timestamp::from(11))
            .sign_with_keys(&reader)
            .unwrap();
        let reminder = EventBuilder::new(
            Kind::Custom(buzz_core::kind::KIND_EVENT_REMINDER as u16),
            "follow up",
        )
        .tags([
            Tag::parse(["h", channel]).unwrap(),
            Tag::parse(["p", &reader.public_key().to_hex()]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(12))
        .sign_with_keys(&author)
        .unwrap();
        let report = EventBuilder::new(Kind::Custom(buzz_core::kind::KIND_REPORT as u16), "spam")
            .tags([Tag::parse(["e", &message.id.to_hex()]).unwrap()])
            .custom_created_at(Timestamp::from(13))
            .sign_with_keys(&reader)
            .unwrap();
        for event in [&message, &reaction, &reminder, &report] {
            runtime.save_upstream_event(event).await.unwrap();
        }

        for (filter, expected) in [
            (
                json!({"kinds": [KIND_STREAM_MESSAGE], "#h": [channel]}),
                message.id.to_hex(),
            ),
            (
                json!({"kinds": [buzz_core::kind::KIND_REACTION], "#e": [message.id.to_hex()]}),
                reaction.id.to_hex(),
            ),
            (
                json!({"kinds": [buzz_core::kind::KIND_EVENT_REMINDER], "#p": [reader.public_key().to_hex()]}),
                reminder.id.to_hex(),
            ),
            (
                json!({"kinds": [buzz_core::kind::KIND_REPORT], "#e": [message.id.to_hex()]}),
                report.id.to_hex(),
            ),
        ] {
            let values = runtime.query_values(&[filter]).await.unwrap();
            assert_eq!(values.as_array().unwrap()[0]["id"], expected);
        }
        let search = runtime
            .query_values(&[json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "search": "searchable",
            })])
            .await
            .unwrap();
        assert_eq!(search.as_array().unwrap()[0]["id"], message.id.to_hex());
    }

    #[tokio::test]
    #[ignore = "run with scripts/benchmark-local-relay.sh"]
    async fn benchmark_cold_warm_sidebar_channel_and_refresh_reads() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let requests = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let server_requests = requests.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let requests = server_requests.clone();
                tokio::spawn(async move {
                    let mut buffer = vec![0u8; 64 * 1024];
                    let _ = stream.read(&mut buffer).await;
                    requests.fetch_add(1, Ordering::Relaxed);
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    let _ = stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                        )
                        .await;
                });
            }
        });
        let direct_keys = Keys::generate();
        let direct = crate::client::TuiRelayClient::new(
            format!("http://{address}"),
            &direct_keys.secret_key().to_secret_hex(),
            None,
        )
        .unwrap();
        let direct_sidebar_started = Instant::now();
        let _ = direct.list_channels(true).await.unwrap();
        let direct_sidebar_us = duration_micros(direct_sidebar_started.elapsed());
        let direct_switch_started = Instant::now();
        let page = direct
            .channel_window("9ba26a41-91b9-4c57-83a9-08afd46330d2", 80, None)
            .await
            .unwrap();
        assert!(!page.valid);
        let _ = direct
            .query_messages(&[crate::client::TuiRelayClient::channel_history_filter(
                "9ba26a41-91b9-4c57-83a9-08afd46330d2",
                80,
            )])
            .await
            .unwrap();
        let direct_channel_switch_us = duration_micros(direct_switch_started.elapsed());
        let direct_refresh_started = Instant::now();
        for _ in 0..10 {
            let _ = direct
                .query_values(&[json!({
                    "kinds": [KIND_STREAM_MESSAGE],
                    "#h": ["9ba26a41-91b9-4c57-83a9-08afd46330d2"],
                    "limit": 80,
                })])
                .await
                .unwrap();
        }
        let direct_ten_refreshes_us = duration_micros(direct_refresh_started.elapsed());

        let temp = TempDir::new().unwrap();
        let keys = Keys::generate();
        let channel = "9ba26a41-91b9-4c57-83a9-08afd46330d2";
        let cold_started = Instant::now();
        let runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://benchmark.invalid",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        let cold_open_us = duration_micros(cold_started.elapsed());

        for index in 0..500 {
            let fixture = event(
                &keys,
                1_000 + index,
                &format!("benchmark fixture {index}"),
                vec![Tag::parse(["h", channel]).unwrap()],
            );
            runtime.save_upstream_event(&fixture).await.unwrap();
        }
        let membership = EventBuilder::new(
            Kind::Custom(buzz_core::kind::KIND_NIP29_GROUP_MEMBERS as u16),
            "",
        )
        .tags([
            Tag::parse(["d", channel]).unwrap(),
            Tag::parse(["p", &keys.public_key().to_hex()]).unwrap(),
        ])
        .sign_with_keys(&keys)
        .unwrap();
        let metadata = EventBuilder::new(
            Kind::Custom(buzz_core::kind::KIND_NIP29_GROUP_METADATA as u16),
            "",
        )
        .tags([
            Tag::parse(["d", channel]).unwrap(),
            Tag::parse(["name", "benchmark"]).unwrap(),
        ])
        .sign_with_keys(&keys)
        .unwrap();
        runtime.save_upstream_event(&membership).await.unwrap();
        runtime.save_upstream_event(&metadata).await.unwrap();

        let sidebar_started = Instant::now();
        let _ = runtime
            .query_values(&[json!({
                "kinds": [buzz_core::kind::KIND_NIP29_GROUP_MEMBERS],
                "#p": [keys.public_key().to_hex()],
                "limit": 500,
            })])
            .await
            .unwrap();
        let _ = runtime
            .query_values(&[json!({
                "kinds": [buzz_core::kind::KIND_NIP29_GROUP_METADATA],
                "#d": [channel],
                "limit": 500,
            })])
            .await
            .unwrap();
        let sidebar_us = duration_micros(sidebar_started.elapsed());

        let switch_started = Instant::now();
        let _ = runtime
            .query_values(&[json!({
                "kinds": [KIND_STREAM_MESSAGE],
                "#h": [channel],
                "limit": 80,
                "top_level": true,
                "include_summaries": true,
            })])
            .await
            .unwrap();
        let channel_switch_us = duration_micros(switch_started.elapsed());

        let refresh_started = Instant::now();
        for _ in 0..10 {
            let _ = runtime
                .query_values(&[json!({
                    "kinds": [KIND_STREAM_MESSAGE],
                    "#h": [channel],
                    "limit": 80,
                })])
                .await
                .unwrap();
        }
        let ten_refreshes_us = duration_micros(refresh_started.elapsed());
        runtime.shutdown();
        drop(runtime);
        let warm_started = Instant::now();
        let warm_runtime = LocalRelayRuntime::open(
            temp.path(),
            "https://benchmark.invalid",
            &keys.public_key().to_hex(),
        )
        .unwrap();
        let _ = warm_runtime
            .query_values(&[json!({
                "kinds": [buzz_core::kind::KIND_NIP29_GROUP_MEMBERS],
                "#p": [keys.public_key().to_hex()],
                "limit": 500,
            })])
            .await
            .unwrap();
        let warm_startup_us = duration_micros(warm_started.elapsed());
        println!(
            "{}",
            json!({
                "fixture_events": 502,
                "control_rtt_ms": 25,
                "control_sidebar_us": direct_sidebar_us,
                "control_channel_switch_us": direct_channel_switch_us,
                "control_ten_refreshes_us": direct_ten_refreshes_us,
                "control_upstream_requests": requests.load(Ordering::Relaxed),
                "cold_open_us": cold_open_us,
                "warm_startup_us": warm_startup_us,
                "sidebar_us": sidebar_us,
                "channel_switch_us": channel_switch_us,
                "ten_refreshes_us": ten_refreshes_us,
                "upstream_requests_for_cached_reads": 0,
            })
        );
        server.abort();
    }
}
