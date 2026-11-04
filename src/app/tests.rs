use super::*;
use crate::acp::AcpSupervisorConfig;
use crate::acp::{AgentRuntime, AgentStatus};
use nostr::Keys;

pub(crate) fn test_app() -> App {
    let workspace_config = WorkspaceConfig::with_default("http://localhost:3000");
    let store_dir = tempfile::tempdir().expect("test store");
    let mut app = App::new(AppConfig {
        cli: BuzzCli::new("http://localhost:3000".to_string(), None, None),
        acp: AcpSupervisor::new(AcpSupervisorConfig {
            acp_binary: "buzz-acp".to_string(),
            relay_url: "ws://localhost:3000".to_string(),
            runtimes: Vec::new(),
            default_private_key: None,
            default_auth_tag: None,
            default_agent_owner: None,
            runtime_private_keys: BTreeMap::new(),
            runtime_auth_tags: BTreeMap::new(),
            mcp_command: String::new(),
        }),
        acp_binary: "buzz-acp".to_string(),
        startup_notice: None,
        managed_agent_store: ManagedAgentStore::default(),
        managed_agent_store_path: store_dir.path().join("agents.json"),
        workspace_config,
        workspace_store_path: store_dir.path().join("workspaces.json"),
        identity_store: IdentityStore::new(store_dir.path().join("identity.key")),
        identity_from_env: false,
    });
    app.test_store_dir = Some(store_dir);
    app
}

fn set_test_identity(app: &mut App) -> String {
    let keys = Keys::generate();
    app.cli.set_identity(
        keys.secret_key()
            .to_bech32()
            .expect("generated secret key is bech32-encodable"),
        None,
    );
    keys.public_key().to_hex()
}

#[test]
fn collapsed_panels_reveal_only_for_required_focus() {
    let mut app = test_app();
    assert!(!app.detail_panel_effectively_visible());
    assert!(!app.agent_panel_effectively_visible());

    app.focus = Focus::Profile;
    assert!(app.detail_panel_effectively_visible());
    assert!(!app.agent_panel_effectively_visible());

    app.focus = Focus::Agents;
    assert!(app.detail_panel_effectively_visible());
    assert!(app.agent_panel_effectively_visible());
}

#[test]
fn showing_or_focusing_agents_requests_relay_directory_refresh() {
    let mut app = test_app();
    assert!(!app.relay_agents_refresh_requested);

    app.focus_agents();
    assert_eq!(app.focus, Focus::Agents);
    assert!(app.relay_agents_refresh_requested);

    app.relay_agents_refresh_requested = false;
    app.set_agent_panel_visible(true);
    assert!(app.relay_agents_refresh_requested);

    app.relay_agents_refresh_requested = false;
    app.focus = Focus::Composer;
    app.next_focus();
    assert_eq!(app.focus, Focus::Agents);
    assert!(app.relay_agents_refresh_requested);

    app.relay_agents_refresh_requested = false;
    app.focus = Focus::Sidebar;
    app.previous_focus();
    assert_eq!(app.focus, Focus::Agents);
    assert!(app.relay_agents_refresh_requested);
}

#[test]
fn requested_relay_directory_refresh_is_consumed_once() {
    let mut app = test_app();
    app.set_agent_panel_visible(true);

    assert!(app.take_relay_agents_refresh_request());

    assert!(!app.relay_agents_refresh_requested);
    assert!(!app.take_relay_agents_refresh_request());
}

#[test]
fn scrolling_down_opens_hidden_message_detail_panel() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.messages = vec![Message {
        id: "event-1".to_string(),
        content: "a long message".to_string(),
        ..Message::default()
    }];

    app.scroll_message_detail_down();

    assert!(app.detail_panel_visible);
    assert!(app.workspace_config.layout.detail_panel_visible);
    assert_eq!(app.message_detail_scroll, 8);
    assert_eq!(app.status, "Opened and scrolled message detail");
}

#[test]
fn scrolling_down_without_a_message_keeps_detail_panel_hidden() {
    let mut app = test_app();
    app.focus = Focus::Timeline;

    app.scroll_message_detail_down();

    assert!(!app.detail_panel_visible);
    assert_eq!(app.message_detail_scroll, 0);
    assert_eq!(app.status, "No message selected");
}

fn test_channel(id: &str, name: &str) -> Channel {
    Channel {
        id: id.to_string(),
        name: name.to_string(),
        kind: ConversationKind::Channel,
        ..Channel::default()
    }
}

fn test_reminder(id: &str, status: crate::client::ReminderStatus) -> Reminder {
    Reminder {
        id: id.to_string(),
        not_before: Some(now_seconds().saturating_sub(1)),
        content: crate::client::ReminderContent {
            target: Some(ReminderTarget {
                event_id: format!("event-{id}"),
                channel_id: "channel-1".to_string(),
                preview: format!("preview {id}"),
                author_pubkey: "author".to_string(),
            }),
            note: None,
            status,
        },
        created_at: 1,
        event_id: format!("relay-{id}"),
    }
}

fn test_managed_runtime(id: &str, label: &str) -> AgentRuntime {
    AgentRuntime {
        id: id.to_string(),
        label: label.to_string(),
        relay_url: Some("ws://localhost:3000".to_string()),
        acp_command: None,
        command: "echo".to_string(),
        args: Vec::new(),
        model: None,
        thinking_effort: None,
        max_output_tokens: None,
        mcp_command: None,
        turn_timeout_seconds: None,
        system_prompt: None,
        respond_to: "owner-only".to_string(),
        respond_to_allowlist: Vec::new(),
        reply_placement: "thread-direct-mentions".to_string(),
        managed: true,
        start_on_launch: false,
        initial_status: AgentStatus::Stopped,
        available: true,
        install_hint: String::new(),
        last_error: None,
        log_path: None,
        repos_dir: None,
    }
}

fn test_relay_agent(pubkey: &str, name: &str) -> RelayAgentInfo {
    RelayAgentInfo {
        pubkey: pubkey.to_string(),
        owner_pubkey: None,
        name: name.to_string(),
        agent_type: "agent".to_string(),
        channels: Vec::new(),
        channel_ids: vec!["one".to_string()],
        capabilities: Vec::new(),
        status: "offline".to_string(),
        respond_to: Some("anyone".to_string()),
        respond_to_allowlist: Vec::new(),
        model: None,
        provider: None,
        persona_id: None,
        managed_by: None,
        management_mode: None,
        manager_pubkey: None,
        health_status: None,
        health_detail: None,
        health_restarts: None,
        health_updated_at: None,
        created_at: 1,
    }
}

#[test]
fn relay_agent_availability_accepts_owner_allowlist_and_shared_anyone() {
    const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let joined_channel_ids = BTreeSet::from(["one".to_string()]);

    let mut owned = test_relay_agent("11", "Owned");
    owned.owner_pubkey = Some(ME.to_uppercase());
    owned.respond_to = Some("owner-only".to_string());
    owned.channel_ids.clear();
    assert!(agents::relay_agent_is_available_to_user(
        &owned,
        Some(ME),
        &BTreeSet::new(),
    ));

    let mut allowlisted = test_relay_agent("22", "Allowlisted");
    allowlisted.respond_to = Some("allowlist".to_string());
    allowlisted.respond_to_allowlist = vec![ME.to_uppercase()];
    allowlisted.channel_ids.clear();
    assert!(agents::relay_agent_is_available_to_user(
        &allowlisted,
        Some(ME),
        &BTreeSet::new(),
    ));

    let shared_anyone = test_relay_agent("33", "Shared");
    assert!(agents::relay_agent_is_available_to_user(
        &shared_anyone,
        Some(ME),
        &joined_channel_ids,
    ));
}

#[test]
fn relay_agent_availability_rejects_agents_this_identity_cannot_invoke() {
    const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SOMEONE_ELSE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    let mut not_allowlisted = test_relay_agent("11", "Not allowlisted");
    not_allowlisted.respond_to = Some("allowlist".to_string());
    not_allowlisted.respond_to_allowlist = vec![SOMEONE_ELSE.to_string()];
    assert!(!agents::relay_agent_is_available_to_user(
        &not_allowlisted,
        Some(ME),
        &BTreeSet::new(),
    ));

    let unshared_anyone = test_relay_agent("22", "Unshared");
    assert!(!agents::relay_agent_is_available_to_user(
        &unshared_anyone,
        Some(ME),
        &BTreeSet::new(),
    ));

    let mut someone_elses = test_relay_agent("33", "Someone else's");
    someone_elses.owner_pubkey = Some(SOMEONE_ELSE.to_string());
    someone_elses.respond_to = Some("owner-only".to_string());
    assert!(!agents::relay_agent_is_available_to_user(
        &someone_elses,
        Some(ME),
        &BTreeSet::from(["one".to_string()]),
    ));
}

fn palette_action_commands(app: &App) -> Vec<palette::Command> {
    app.palette_results()
        .into_iter()
        .filter_map(|result| match result {
            palette::PaletteResult::Action(command) => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn nostr_pubkey_uri_formats_nip27_uri() {
    assert_eq!(
        nostr_pubkey_uri("7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e")
            .as_deref(),
        Some("nostr:npub10elfcs4fr0l0r8af98jlmgdh9c8tcxjvz9qkw038js35mp4dma8qzvjptg")
    );
    assert_eq!(nostr_pubkey_uri("not-a-pubkey"), None);
}

#[test]
fn insert_selected_agent_mention_keeps_pubkey_out_of_composer() {
    const AGENT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.acp
        .upsert_runtime(test_managed_runtime(AGENT, "Helper"), None, None);

    app.insert_selected_agent_mention();

    assert_eq!(app.focus, Focus::Composer);
    assert_eq!(app.composer, "@Helper ");
    assert_eq!(
        app.composer_mentions.get("Helper").map(String::as_str),
        Some(AGENT)
    );
    assert_eq!(app.channel_draft_count("one"), 1);

    app.flush_drafts();
    app.composer.clear();
    app.composer_mentions.clear();
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "@Helper ");
    assert_eq!(
        app.composer_mentions.get("Helper").map(String::as_str),
        Some(AGENT)
    );
    assert_eq!(
        app.workspace_config
            .draft_mentions
            .values()
            .next()
            .and_then(|mentions| mentions.get("Helper"))
            .map(String::as_str),
        Some(AGENT)
    );
}

#[test]
fn insert_selected_contact_mention_keeps_pubkey_out_of_composer() {
    const CONTACT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.contacts = vec![Contact {
        pubkey: CONTACT.to_string(),
        relay_url: String::new(),
        petname: "Ada Lovelace".to_string(),
    }];

    app.insert_selected_contact_mention();

    assert_eq!(app.focus, Focus::Composer);
    assert_eq!(app.composer, "@Ada Lovelace ");
    assert_eq!(
        app.composer_mentions
            .get("Ada Lovelace")
            .map(String::as_str),
        Some(CONTACT)
    );
    assert_eq!(app.channel_draft_count("one"), 1);
}

#[test]
fn agent_entries_exclude_relay_matches_already_managed_locally() {
    const LOCAL: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    const RELAY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    app.acp
        .upsert_runtime(test_managed_runtime(LOCAL, "Local"), None, None);
    app.relay_agents = vec![
        test_relay_agent(LOCAL, "Local Relay"),
        test_relay_agent(RELAY, "Relay Only"),
    ];

    let entries = app.agent_entries();

    assert_eq!(entries.len(), 2);
    assert!(matches!(entries[0], AgentListEntry::Local(_)));
    assert!(matches!(entries[1], AgentListEntry::Relay(_)));
    assert!(matches!(
        entries[1],
        AgentListEntry::Relay(agent) if agent.pubkey == RELAY
    ));
}

#[test]
fn agent_entries_include_unavailable_relay_agents() {
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    let available = test_relay_agent("11", "Available");
    let mut unshared = test_relay_agent("22", "Unshared");
    unshared.channel_ids = vec!["two".to_string()];
    let mut owner_only = test_relay_agent("33", "Owner only");
    owner_only.respond_to = Some("owner-only".to_string());
    app.relay_agents = vec![unshared, owner_only, available];

    let entries = app.agent_entries();

    assert!(matches!(
        entries.as_slice(),
        [
            AgentListEntry::Relay(available),
            AgentListEntry::Relay(unshared),
            AgentListEntry::Relay(owner_only),
        ] if available.name == "Available"
            && unshared.name == "Unshared"
            && owner_only.name == "Owner only"
    ));
    assert_eq!(app.available_relay_agents().count(), 1);
}

#[test]
fn agent_display_entries_separate_local_available_and_other_relay_sections() {
    const LOCAL: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    const RELAY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    app.acp
        .upsert_runtime(test_managed_runtime(LOCAL, "Local"), None, None);
    let mut other = test_relay_agent(OTHER, "Other");
    other.respond_to = Some("owner-only".to_string());
    app.relay_agents = vec![other, test_relay_agent(RELAY, "Relay Only")];

    let entries = app.agent_display_entries();

    assert!(matches!(
        entries.as_slice(),
        [
            AgentDisplayEntry::Header("Local ACP agents"),
            AgentDisplayEntry::Entry(AgentListEntry::Local(_)),
            AgentDisplayEntry::Header("Available relay agents"),
            AgentDisplayEntry::Entry(AgentListEntry::Relay(available)),
            AgentDisplayEntry::Header("Other announced agents"),
            AgentDisplayEntry::Entry(AgentListEntry::Relay(other)),
        ] if available.pubkey == RELAY && other.pubkey == OTHER
    ));
    app.selected_agent = 1;
    assert_eq!(app.selected_agent_display_index(), Some(3));
    app.selected_agent = 2;
    assert_eq!(app.selected_agent_display_index(), Some(5));
}

#[test]
fn agent_arrow_navigation_moves_through_long_relay_directory() {
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    app.relay_agents = (0..30)
        .map(|index| test_relay_agent(&format!("{index:064x}"), &format!("Relay Agent {index:02}")))
        .collect();

    for _ in 0..20 {
        app.move_agent_selection(1);
    }

    assert_eq!(app.selected_agent, 20);
    assert_eq!(app.selected_agent_display_index(), Some(23));
    assert!(matches!(
        app.selected_agent_entry(),
        Some(AgentListEntry::Relay(agent)) if agent.name == "Relay Agent 20"
    ));

    app.move_agent_selection(-1);
    assert_eq!(app.selected_agent, 19);
}

#[test]
fn insert_selected_relay_agent_mention_keeps_pubkey_out_of_composer() {
    const AGENT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.joined_channel_ids.insert("one".to_string());
    app.relay_agents = vec![test_relay_agent(AGENT, "Relay Helper")];
    app.selected_agent = 0;

    app.insert_selected_agent_mention();

    assert_eq!(app.focus, Focus::Composer);
    assert_eq!(app.composer, "@Relay Helper ");
    assert_eq!(
        app.composer_mentions
            .get("Relay Helper")
            .map(String::as_str),
        Some(AGENT)
    );
}

#[test]
fn unavailable_relay_agent_is_visible_but_cannot_be_mentioned() {
    const AGENT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    let mut agent = test_relay_agent(AGENT, "Private Helper");
    agent.respond_to = Some("owner-only".to_string());
    app.relay_agents = vec![agent];

    assert!(matches!(
        app.agent_entries().as_slice(),
        [AgentListEntry::Relay(agent)] if agent.name == "Private Helper"
    ));

    app.insert_selected_agent_mention();

    assert!(app.composer.is_empty());
    assert_eq!(
        app.status,
        "This relay agent is not available to the current identity"
    );
}

#[tokio::test]
async fn relay_only_agent_local_controls_are_gated() {
    const AGENT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    app.relay_agents = vec![test_relay_agent(AGENT, "Relay Helper")];
    app.selected_agent = 0;

    app.toggle_selected_agent().await;
    assert!(app.status.contains("local controls are disabled"));

    app.focus_memory().await;
    assert_eq!(app.status, "Select a managed agent before opening memory");
}

#[tokio::test]
async fn relay_only_agent_delete_and_autostart_are_gated() {
    const AGENT: &str = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut app = test_app();
    app.joined_channel_ids.insert("one".to_string());
    app.relay_agents = vec![test_relay_agent(AGENT, "Relay Helper")];
    app.selected_agent = 0;

    app.delete_selected_managed_agent().await;
    assert_eq!(app.status, "Only local managed agents can be deleted");

    app.toggle_selected_agent_autostart().await;
    assert_eq!(
        app.status,
        "Start-on-launch is only available for local managed agents"
    );
}

#[test]
fn workspace_view_reset_clears_relay_directory_agents() {
    let mut app = test_app();
    app.workspace_config.layout.agent_panel_visible = true;
    app.relay_agents = vec![test_relay_agent(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "Relay Only",
    )];
    app.selected_agent = 0;

    app.reset_workspace_view_state();

    assert!(app.relay_agents.is_empty());
    assert!(app.relay_agents_refresh_requested);
    assert_eq!(app.selected_agent, 0);
}

#[test]
fn parse_workflow_inputs_accepts_json_object_only() {
    assert!(parse_workflow_inputs(r#"{"branch":"main"}"#).is_ok());
    assert_eq!(
        parse_workflow_inputs("[]"),
        Err("workflow inputs must be an object")
    );
    assert_eq!(parse_workflow_inputs("{"), Err("invalid workflow inputs"));
}

#[test]
fn create_workflow_starts_with_basic_template() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "ops")];

    app.focus_create_workflow();

    assert_eq!(app.focus, Focus::WorkflowEdit);
    assert!(app.workflow_yaml.contains("name: \"New workflow\""));
    assert!(app.workflow_yaml.contains("on: message_posted"));
    assert!(app.workflow_yaml.contains("action: send_message"));
}

#[test]
fn workflow_editor_can_load_digest_templates_and_newlines() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "ops")];
    app.focus_create_workflow();

    app.use_scheduled_digest_workflow_template();
    assert!(app.workflow_yaml.contains("on: schedule"));
    assert!(app.workflow_yaml.contains("cron: \"0 9 * * 1-5\""));
    assert!(app.workflow_yaml.contains("\"repo\":\"cashubtc/cdk\""));

    app.use_webhook_digest_workflow_template();
    assert!(app.workflow_yaml.contains("on: webhook"));
    assert!(app.workflow_yaml.contains("{{trigger.summary}}"));

    app.workflow_yaml.clear();
    app.workflow_yaml_cursor = 0;
    app.workflow_yaml_push('a');
    app.workflow_yaml_newline();
    app.workflow_yaml_push('b');
    assert_eq!(app.workflow_yaml, "a\nb");

    app.workflow_yaml_left();
    app.workflow_yaml_push('!');
    assert_eq!(app.workflow_yaml, "a\n!b");
    app.workflow_yaml_delete();
    assert_eq!(app.workflow_yaml, "a\n!");
    app.workflow_yaml_home();
    app.workflow_yaml_push('#');
    assert_eq!(app.workflow_yaml, "a\n#!");
    app.workflow_yaml_end();
    app.workflow_yaml_push('?');
    assert_eq!(app.workflow_yaml, "a\n#!?");

    app.workflow_yaml = "alpha\nb\ncharlie".to_string();
    app.workflow_yaml_cursor = app.workflow_yaml.len();
    app.workflow_yaml_up();
    assert_eq!(app.workflow_yaml_cursor, "alpha\nb".len());
    app.workflow_yaml_up();
    assert_eq!(app.workflow_yaml_cursor, "a".len());
    app.workflow_yaml_down();
    assert_eq!(app.workflow_yaml_cursor, "alpha\nb".len());
    app.workflow_yaml_down();
    assert_eq!(app.workflow_yaml_cursor, "alpha\nb\nc".len());
}

#[test]
fn channel_drafts_are_scoped_by_channel() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one"), test_channel("two", "two")];

    app.selected_channel = 0;
    app.composer = "draft one".to_string();
    app.save_active_channel_draft();
    app.selected_channel = 1;
    app.composer = "draft two".to_string();
    app.save_active_channel_draft();

    app.selected_channel = 0;
    app.composer.clear();
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "draft one");

    app.selected_channel = 1;
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "draft two");
}

#[test]
fn channel_drafts_are_scoped_by_thread_root() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];

    app.composer = "top-level".to_string();
    app.save_active_channel_draft();
    app.thread_root = Some("root-1".to_string());
    app.composer = "thread reply".to_string();
    app.save_active_channel_draft();

    app.thread_root = None;
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "top-level");

    app.thread_root = Some("root-1".to_string());
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "thread reply");
}

#[tokio::test]
async fn sidebar_movement_does_not_reload_active_conversation() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one"), test_channel("two", "two")];
    app.selected_channel = 0;
    app.active_channel_id = Some("one".to_string());
    app.messages = vec![Message {
        id: "message-one".to_string(),
        channel_id: "one".to_string(),
        content: "still loaded".to_string(),
        ..Message::default()
    }];
    app.nav_current = app.nav_snapshot();

    app.move_selection(1).await;
    app.track_navigation();

    assert_eq!(app.selected_channel, 1);
    assert_eq!(
        app.active_channel()
            .as_ref()
            .map(|channel| channel.id.as_str()),
        Some("one"),
    );
    assert_eq!(app.messages.len(), 1);
    assert_eq!(app.messages[0].channel_id, "one");
    assert!(app.nav_back.is_empty());
    assert!(app.status.contains("Enter opens"));
}

#[tokio::test]
async fn opening_uncached_channel_returns_with_background_refresh_pending() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one"), test_channel("two", "two")];
    app.selected_channel = 1;
    app.messages = vec![Message {
        id: "old-message".to_string(),
        channel_id: "one".to_string(),
        ..Message::default()
    }];

    app.load_selected_channel().await;

    assert_eq!(app.active_channel_id.as_deref(), Some("two"));
    assert!(app.messages.is_empty());
    assert!(app.pending_active_refresh);
    assert_eq!(app.loading_channel_id.as_deref(), Some("two"));
    assert_eq!(app.status, "Opening #two…");
}

#[tokio::test]
async fn opening_cached_channel_paints_and_queues_read_state_without_network() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.channel_snapshot_cache.insert(
        "one".to_string(),
        ChannelSnapshot {
            messages: vec![Message {
                id: "cached-message".to_string(),
                channel_id: "one".to_string(),
                created_at: 42,
                ..Message::default()
            }],
            ..ChannelSnapshot::default()
        },
    );

    app.load_selected_channel().await;

    assert_eq!(
        app.messages.first().map(|message| message.id.as_str()),
        Some("cached-message")
    );
    assert!(app.pending_active_refresh);
    assert!(app.pending_read_state_sync);
    let target = app
        .take_read_state_sync_target()
        .expect("cached open should queue read-state sync");
    assert_eq!(target.contexts.get("one"), Some(&42));
    assert!(!app.pending_read_state_sync);
}

#[test]
fn composer_input_updates_active_channel_draft() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];

    app.composer_push('h');
    app.composer_push('i');
    app.composer.clear();
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "hi");

    app.composer_pop();
    app.composer_pop();
    assert!(app.channel_drafts.is_empty());
}

#[test]
fn composer_cursor_edits_inside_multiline_text() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];

    for ch in "helo".chars() {
        app.composer_push(ch);
    }
    app.composer_left();
    app.composer_push('l');
    assert_eq!(app.composer, "hello");
    assert_eq!(app.composer_cursor, 4);

    app.composer_delete();
    assert_eq!(app.composer, "hell");
    app.composer_newline();
    for ch in "world".chars() {
        app.composer_push(ch);
    }
    app.composer_home();
    app.composer_push('>');
    assert_eq!(app.composer, "hell\n>world");
    app.composer_end();
    assert_eq!(app.composer_cursor, app.composer.len());
}

#[test]
fn composer_completion_inserts_at_cursor_and_saves_draft() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one"), test_channel("two", "random")];

    for ch in "see #ra".chars() {
        app.composer_push(ch);
    }
    assert_eq!(
        app.composer_completion.as_ref().map(|state| state.kind),
        Some(CompletionKind::Channel)
    );

    assert!(app.accept_completion());
    assert_eq!(app.composer, "see #random ");
    assert_eq!(app.composer_cursor, app.composer.len());
    assert_eq!(app.channel_draft_count("one"), 1);
}

#[test]
fn snippet_create_edit_delete_and_validation() {
    let mut app = test_app();

    app.focus_create_snippet();
    app.save_snippet();
    assert_eq!(app.status, "Snippet name is empty");

    app.snippet_name = "Greeting".to_string();
    app.save_snippet();
    assert_eq!(app.status, "Snippet content is empty");

    app.snippet_content = " hello \n".to_string();
    app.save_snippet();
    assert_eq!(app.workspace_config.snippets.len(), 1);
    assert_eq!(app.workspace_config.snippets[0].name, "Greeting");
    assert_eq!(app.workspace_config.snippets[0].content, " hello \n");
    assert_eq!(app.focus, Focus::Snippets);

    app.focus_edit_snippet();
    app.snippet_name = "Daily greeting".to_string();
    app.snippet_content = "good morning".to_string();
    app.save_snippet();
    assert_eq!(app.workspace_config.snippets.len(), 1);
    assert_eq!(app.workspace_config.snippets[0].name, "Daily greeting");
    assert_eq!(app.workspace_config.snippets[0].content, "good morning");

    app.delete_selected_snippet();
    assert!(app.workspace_config.snippets.is_empty());
}

#[test]
fn snippet_insert_into_empty_composer() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.workspace_config.snippets.push(SavedSnippet {
        id: "greeting".to_string(),
        name: "Greeting".to_string(),
        content: "hello".to_string(),
    });

    app.insert_selected_snippet();

    assert_eq!(app.composer, "hello");
    assert_eq!(app.composer_cursor, "hello".len());
    assert_eq!(app.focus, Focus::Composer);
    assert_eq!(app.channel_draft_count("one"), 1);
}

#[test]
fn snippet_insert_into_middle_of_composer_preserves_draft() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.workspace_config.snippets.push(SavedSnippet {
        id: "target".to_string(),
        name: "Target".to_string(),
        content: "beautiful ".to_string(),
    });
    app.composer = "hello world".to_string();
    app.composer_cursor = "hello ".len();
    app.save_active_channel_draft();

    app.insert_selected_snippet();

    assert_eq!(app.composer, "hello beautiful world");
    assert_eq!(app.composer_cursor, "hello beautiful ".len());
    app.composer.clear();
    app.restore_active_channel_draft();
    assert_eq!(app.composer, "hello beautiful world");
}

#[test]
fn snippet_editor_field_switching_and_content_newline() {
    let mut app = test_app();
    app.focus_create_snippet();

    app.snippet_input_push('a');
    app.next_snippet_edit_field();
    app.snippet_input_push('b');
    app.snippet_content_newline();
    app.snippet_input_push('c');
    app.previous_snippet_edit_field();
    app.snippet_input_push('!');

    assert_eq!(app.snippet_name, "a!");
    assert_eq!(app.snippet_content, "b\nc");
}

#[test]
fn author_label_prefers_human_labels_over_short_pubkey() {
    const CONTACT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const AGENT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const PROFILE: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    const UNKNOWN: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
    let mut app = test_app();
    app.contacts.push(Contact {
        pubkey: CONTACT.to_string(),
        relay_url: String::new(),
        petname: "Ada".to_string(),
    });
    app.acp
        .upsert_runtime(test_managed_runtime(AGENT, "cdk-review-agent"), None, None);
    app.author_profiles.insert(
        PROFILE.to_string(),
        UserProfile {
            pubkey: PROFILE.to_string(),
            display_name: "Profile Name".to_string(),
            ..UserProfile::default()
        },
    );

    assert_eq!(app.author_label(CONTACT), "Ada");
    assert_eq!(app.author_label(AGENT), "cdk-review-agent");
    assert_eq!(app.author_label(PROFILE), "Profile Name");
    assert_eq!(app.author_label(UNKNOWN), "dddddddd");
}

#[test]
fn mention_completion_keeps_pubkey_out_of_composer() {
    let mut app = test_app();
    let pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    app.acp
        .upsert_runtime(test_managed_runtime(pubkey, "cdk-review-agent"), None, None);

    for ch in "ask @cdk".chars() {
        app.composer_push(ch);
    }
    assert_eq!(
        app.composer_completion.as_ref().map(|state| state.kind),
        Some(CompletionKind::Mention)
    );

    assert!(app.accept_completion());
    assert_eq!(app.composer, "ask @cdk-review-agent ");
    assert_eq!(
        app.composer_mentions
            .get("cdk-review-agent")
            .map(String::as_str),
        Some(pubkey)
    );
}

#[test]
fn mention_completion_includes_reachable_relay_agents() {
    let mut app = test_app();
    let pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut agent = test_relay_agent(pubkey, "Relay Helper");
    agent.respond_to = Some("anyone".to_string());
    agent.channel_ids = vec!["one".to_string()];
    app.channels = vec![test_channel("one", "one")];
    app.joined_channel_ids.insert("one".to_string());
    app.active_channel_id = Some("one".to_string());
    app.relay_agents = vec![agent];

    for ch in "ask @relay".chars() {
        app.composer_push(ch);
    }

    let completion = app.composer_completion.as_ref().expect("completion");
    assert_eq!(completion.kind, CompletionKind::Mention);
    assert_eq!(completion.matches.len(), 1);
    assert_eq!(completion.matches[0].display, "Relay Helper (relay)");
    assert!(app.accept_completion());
    assert_eq!(app.composer, "ask @Relay Helper ");
    assert_eq!(
        app.composer_mentions
            .get("Relay Helper")
            .map(String::as_str),
        Some(pubkey)
    );
}

#[test]
fn mention_completion_hides_unreachable_relay_agents() {
    let mut app = test_app();
    let pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let mut agent = test_relay_agent(pubkey, "Relay Helper");
    agent.respond_to = Some("owner-only".to_string());
    app.relay_agents = vec![agent];

    for ch in "ask @relay".chars() {
        app.composer_push(ch);
    }

    assert!(app.composer_completion.is_none());
}

#[test]
fn mention_completion_preserves_same_name_agents_by_pubkey() {
    let mut app = test_app();
    let local_pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let relay_pubkey = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    app.acp
        .upsert_runtime(test_managed_runtime(local_pubkey, "Helper"), None, None);
    app.joined_channel_ids.insert("one".to_string());
    app.relay_agents = vec![test_relay_agent(relay_pubkey, "Helper")];

    for ch in "ask @helper".chars() {
        app.composer_push(ch);
    }

    let completion = app.composer_completion.as_ref().expect("completion");
    let mention_pubkeys = completion
        .matches
        .iter()
        .filter_map(|item| item.mention_pubkey.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(mention_pubkeys.len(), 2);
    assert!(mention_pubkeys.contains(&local_pubkey));
    assert!(mention_pubkeys.contains(&relay_pubkey));
    let displays = completion
        .matches
        .iter()
        .map(|item| item.display.as_str())
        .collect::<Vec<_>>();
    assert!(displays.iter().any(|display| display.contains("7e7e9c42")));
    assert!(displays.iter().any(|display| display.contains("aaaaaaaa")));
}

#[test]
fn confirmation_overlay_restores_focus_without_side_effects() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.messages = vec![Message {
        id: "event-1".to_string(),
        content: "delete me".to_string(),
        ..Message::default()
    }];

    app.request_confirm(ConfirmAction::DeleteMessage);
    assert_eq!(app.focus, Focus::Confirm);
    assert!(app.confirm.is_some());

    app.cancel_confirm();
    assert_eq!(app.focus, Focus::Timeline);
    assert_eq!(app.messages.len(), 1);
    assert!(app.confirm.is_none());
}

#[test]
fn palette_ranks_contextual_commands_and_explains_disabled_actions() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.open_palette();

    let commands = palette_action_commands(&app);
    assert_eq!(
        commands.first().map(|command| command.label),
        Some("Copy message")
    );
    let copy = commands
        .iter()
        .find(|command| command.label == "Copy message")
        .expect("copy command");
    assert_eq!(copy.disabled_reason, Some("select a message first"));
    let delete = commands
        .iter()
        .find(|command| command.label == "Delete message")
        .expect("delete command");
    assert_eq!(delete.disabled_reason, Some("select a message first"));

    app.palette_query = "snippets".to_string();
    let commands = palette_action_commands(&app);
    assert!(commands
        .iter()
        .any(|command| command.label == "Open snippets" && command.enabled));
}

#[test]
fn timeline_reminder_shortcut_populates_selected_message_target() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "general")];
    app.messages = vec![Message {
        id: "event-1".to_string(),
        pubkey: "author-1".to_string(),
        content: "remember this\nwith details".to_string(),
        channel_id: "channel-1".to_string(),
        ..Message::default()
    }];
    app.focus = Focus::Timeline;

    app.start_reminder_for_selected_message();

    assert_eq!(app.focus, Focus::ReminderCreate);
    let target = app.reminder_target.expect("reminder target");
    assert_eq!(target.event_id, "event-1");
    assert_eq!(target.channel_id, "channel-1");
    assert_eq!(target.preview, "remember this");
    assert_eq!(target.author_pubkey, "author-1");
}

#[test]
fn timeline_selection_moves_synchronously_and_clears_reactions() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.channels = vec![test_channel("channel-1", "general")];
    app.messages = vec![
        Message {
            id: "event-1".to_string(),
            content: "first".to_string(),
            channel_id: "channel-1".to_string(),
            ..Message::default()
        },
        Message {
            id: "event-2".to_string(),
            content: "second".to_string(),
            channel_id: "channel-1".to_string(),
            ..Message::default()
        },
    ];
    app.selected_reactions = vec![Reaction {
        emoji: "+".to_string(),
        count: 1,
        pubkeys: vec!["pubkey-1".to_string()],
    }];
    app.message_detail_scroll = 12;

    assert!(app.move_timeline_selection(1));

    assert_eq!(app.selected_message, 1);
    assert_eq!(
        app.selected_timeline_message_id().as_deref(),
        Some("event-2")
    );
    assert_eq!(app.message_detail_scroll, 0);
    assert!(app.selected_reactions.is_empty());

    app.search_results = app.messages.clone();
    app.timeline_mode = TimelineMode::Search;
    app.selected_search_result = 0;
    assert!(app.move_timeline_selection(1));
    assert_eq!(app.selected_search_result, 1);

    app.feed = app.messages.clone();
    app.timeline_mode = TimelineMode::Feed;
    app.selected_feed = 0;
    assert!(app.move_timeline_selection(1));
    assert_eq!(app.selected_feed, 1);

    app.pulse = app.messages.clone();
    app.timeline_mode = TimelineMode::Pulse;
    app.selected_pulse = 0;
    assert!(app.move_timeline_selection(1));
    assert_eq!(app.selected_pulse, 1);
}

#[test]
fn stale_hydrate_reactions_do_not_apply_after_selection_changes() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.channels = vec![test_channel("channel-1", "general")];
    app.messages = vec![
        Message {
            id: "event-1".to_string(),
            channel_id: "channel-1".to_string(),
            ..Message::default()
        },
        Message {
            id: "event-2".to_string(),
            channel_id: "channel-1".to_string(),
            ..Message::default()
        },
    ];
    app.selected_message = 0;
    let stale_target = app.hydrate_target(BTreeSet::new());

    app.selected_message = 1;
    app.apply_hydrate_result(
        &stale_target,
        HydrateResult {
            profiles: Vec::new(),
            reactions: Some(Ok(vec![Reaction {
                emoji: "+".to_string(),
                count: 3,
                pubkeys: vec!["pubkey-1".to_string()],
            }])),
        },
    );

    assert!(app.selected_reactions.is_empty());

    let current_target = app.hydrate_target(BTreeSet::new());
    app.apply_hydrate_result(
        &current_target,
        HydrateResult {
            profiles: Vec::new(),
            reactions: Some(Ok(vec![Reaction {
                emoji: "heart".to_string(),
                count: 1,
                pubkeys: vec!["pubkey-2".to_string()],
            }])),
        },
    );

    assert_eq!(
        app.selected_reactions
            .iter()
            .map(|reaction| reaction.emoji.as_str())
            .collect::<Vec<_>>(),
        vec!["heart"]
    );
}

#[test]
fn primary_refresh_reactions_apply_when_target_had_no_selected_message() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.channels = vec![test_channel("channel-1", "general")];
    let target = app.refresh_target();

    app.apply_refresh_result(
        &target,
        RefreshResult {
            sidebar: None,
            read_state: None,
            unread_counts: None,
            starred_channel_ids: None,
            muted_channel_ids: None,
            channel_sections: None,
            channel_window: None,
            channel_detail_id: None,
            channel_detail: None,
            channel_members: None,
            message_channel_id: Some("channel-1".to_string()),
            messages: Some(Ok(vec![
                Message {
                    id: "event-1".to_string(),
                    channel_id: "channel-1".to_string(),
                    created_at: 1,
                    ..Message::default()
                },
                Message {
                    id: "event-2".to_string(),
                    channel_id: "channel-1".to_string(),
                    created_at: 2,
                    ..Message::default()
                },
            ])),
            feed: None,
            reminders: None,
            profiles: Vec::new(),
            reaction_event_id: Some("event-2".to_string()),
            reactions: Some(Ok(vec![Reaction {
                emoji: "+".to_string(),
                count: 2,
                pubkeys: vec!["pubkey-1".to_string()],
            }])),
        },
    );

    assert_eq!(
        app.selected_timeline_message_id().as_deref(),
        Some("event-2")
    );
    assert_eq!(
        app.selected_reactions
            .iter()
            .map(|reaction| (reaction.emoji.as_str(), reaction.count))
            .collect::<Vec<_>>(),
        vec![("+", 2)]
    );
}

#[test]
fn stale_refresh_preserves_optimistic_message_until_relay_confirmation() {
    let mut app = test_app();
    app.focus = Focus::Timeline;
    app.channels = vec![test_channel("channel-1", "general")];
    let optimistic = Message {
        id: "optimistic-event".to_string(),
        content: "new message".to_string(),
        channel_id: "channel-1".to_string(),
        created_at: 20,
        ..Message::default()
    };
    app.messages = vec![optimistic.clone()];
    app.optimistic_sent_messages
        .insert(optimistic.id.clone(), optimistic.clone());
    let target = app.refresh_target();
    let older = Message {
        id: "older-event".to_string(),
        content: "older message".to_string(),
        channel_id: "channel-1".to_string(),
        created_at: 10,
        ..Message::default()
    };

    app.apply_refresh_result(
        &target,
        RefreshResult {
            message_channel_id: Some("channel-1".to_string()),
            messages: Some(Ok(vec![older.clone()])),
            ..RefreshResult::default()
        },
    );

    assert_eq!(
        app.messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["older-event", "optimistic-event"]
    );
    assert!(app
        .optimistic_sent_messages
        .contains_key("optimistic-event"));
    assert!(app.channel_snapshot_cache["channel-1"]
        .messages
        .iter()
        .any(|message| message.id == "optimistic-event"));

    app.apply_refresh_result(
        &target,
        RefreshResult {
            message_channel_id: Some("channel-1".to_string()),
            messages: Some(Ok(vec![older, optimistic])),
            ..RefreshResult::default()
        },
    );

    assert!(!app
        .optimistic_sent_messages
        .contains_key("optimistic-event"));
    assert_eq!(
        app.messages
            .iter()
            .filter(|message| message.id == "optimistic-event")
            .count(),
        1
    );
}

#[test]
fn failed_optimistic_send_is_removed_from_timeline_and_snapshot() {
    let mut app = test_app();
    let optimistic = Message {
        id: "failed-event".to_string(),
        channel_id: "channel-1".to_string(),
        ..Message::default()
    };
    app.messages = vec![optimistic.clone()];
    app.optimistic_sent_messages
        .insert(optimistic.id.clone(), optimistic.clone());
    app.channel_snapshot_cache.insert(
        "channel-1".to_string(),
        ChannelSnapshot {
            messages: vec![optimistic],
            ..ChannelSnapshot::default()
        },
    );

    assert!(app.remove_timeline_message("failed-event"));

    assert!(app.messages.is_empty());
    assert!(app.optimistic_sent_messages.is_empty());
    assert!(app.channel_snapshot_cache["channel-1"].messages.is_empty());
}

#[test]
fn fallback_refresh_collapses_thread_replies_into_root_badge() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "general")];
    let target = app.refresh_target();

    app.apply_refresh_result(
        &target,
        RefreshResult {
            message_channel_id: Some("channel-1".to_string()),
            messages: Some(Ok(vec![
                Message {
                    id: "root".to_string(),
                    channel_id: "channel-1".to_string(),
                    created_at: 10,
                    ..Message::default()
                },
                Message {
                    id: "reply-1".to_string(),
                    channel_id: "channel-1".to_string(),
                    thread_root_id: Some("root".to_string()),
                    created_at: 20,
                    ..Message::default()
                },
                Message {
                    id: "reply-2".to_string(),
                    channel_id: "channel-1".to_string(),
                    thread_root_id: Some("root".to_string()),
                    created_at: 30,
                    ..Message::default()
                },
            ])),
            channel_window: Some(ChannelWindowMeta {
                active: false,
                summaries: BTreeMap::new(),
                has_more: false,
                next_cursor: None,
            }),
            ..RefreshResult::default()
        },
    );

    assert_eq!(
        app.messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["root"]
    );
    assert_eq!(
        app.thread_summaries.get("root"),
        Some(&ThreadSummary {
            reply_count: 2,
            descendant_count: 2,
            last_reply_at: Some(30),
        })
    );
    assert!(!app.window_active);
    assert_eq!(
        app.channel_snapshot_cache["channel-1"]
            .messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["root"]
    );
}

#[test]
fn fallback_refresh_keeps_forum_comments_in_the_main_view() {
    let mut app = test_app();
    let mut forum = test_channel("forum-1", "forum");
    forum.channel_type = "forum".to_string();
    app.channels = vec![forum];
    let target = app.refresh_target();

    app.apply_refresh_result(
        &target,
        RefreshResult {
            message_channel_id: Some("forum-1".to_string()),
            messages: Some(Ok(vec![
                Message {
                    id: "post".to_string(),
                    channel_id: "forum-1".to_string(),
                    ..Message::default()
                },
                Message {
                    id: "comment".to_string(),
                    channel_id: "forum-1".to_string(),
                    thread_root_id: Some("post".to_string()),
                    ..Message::default()
                },
            ])),
            channel_window: Some(ChannelWindowMeta {
                active: false,
                summaries: BTreeMap::new(),
                has_more: false,
                next_cursor: None,
            }),
            ..RefreshResult::default()
        },
    );

    assert_eq!(app.messages.len(), 2);
    assert!(app.thread_summaries.is_empty());
}

#[test]
fn primary_refresh_applies_channel_members() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "general")];
    app.selected_channel = 0;
    let target = app.refresh_target();

    app.apply_refresh_result(
        &target,
        RefreshResult {
            sidebar: None,
            read_state: None,
            unread_counts: None,
            starred_channel_ids: None,
            muted_channel_ids: None,
            channel_sections: None,
            channel_window: None,
            channel_detail_id: Some("channel-1".to_string()),
            channel_detail: Some(Ok(Some(Channel {
                id: "channel-1".to_string(),
                name: "general".to_string(),
                description: "General chat".to_string(),
                ..Channel::default()
            }))),
            channel_members: Some(Ok(vec![ChannelMember {
                pubkey: "pubkey-1".to_string(),
                role: "admin".to_string(),
            }])),
            message_channel_id: None,
            messages: None,
            feed: None,
            reminders: None,
            profiles: Vec::new(),
            reaction_event_id: None,
            reactions: None,
        },
    );

    assert_eq!(
        app.selected_channel_detail
            .as_ref()
            .map(|channel| channel.description.as_str()),
        Some("General chat")
    );
    assert_eq!(
        app.channel_members
            .iter()
            .map(|member| (member.pubkey.as_str(), member.role.as_str()))
            .collect::<Vec<_>>(),
        vec![("pubkey-1", "admin")]
    );
}

#[test]
fn auxiliary_refresh_does_not_restore_unread_count_for_open_channel() {
    let mut app = test_app();
    app.channels = vec![
        test_channel("channel-1", "general"),
        test_channel("channel-2", "random"),
    ];
    app.active_channel_id = Some("channel-1".to_string());
    let target = app.refresh_target();

    app.apply_refresh_result(
        &target,
        RefreshResult {
            unread_counts: Some(BTreeMap::from([
                ("channel-1".to_string(), 4),
                ("channel-2".to_string(), 2),
            ])),
            ..RefreshResult::default()
        },
    );

    assert_eq!(app.channel_unread_count("channel-1"), None);
    assert_eq!(app.channel_unread_count("channel-2"), Some(2));
}

#[test]
fn sidebar_refresh_preserves_joined_channels_while_browsing_open_channels() {
    let mut app = test_app();
    let mut archived = test_channel("archived", "archived");
    archived.archived = true;

    app.apply_sidebar_refresh(
        ChannelScope::Conversations,
        SidebarData {
            channels: vec![test_channel("joined", "joined"), archived],
            warning: None,
        },
    );
    assert_eq!(
        app.joined_channel_ids,
        BTreeSet::from(["joined".to_string()])
    );

    app.apply_sidebar_refresh(
        ChannelScope::OpenChannels,
        SidebarData {
            channels: vec![test_channel("discoverable", "discoverable")],
            warning: None,
        },
    );
    assert_eq!(
        app.joined_channel_ids,
        BTreeSet::from(["joined".to_string()])
    );
}

#[test]
fn visible_reminders_hide_cancelled_and_done() {
    let mut app = test_app();
    app.reminders = vec![
        test_reminder("pending", crate::client::ReminderStatus::Pending),
        test_reminder("done", crate::client::ReminderStatus::Done),
        test_reminder("cancelled", crate::client::ReminderStatus::Cancelled),
    ];

    assert_eq!(
        app.visible_reminders()
            .iter()
            .map(|reminder| reminder.id.as_str())
            .collect::<Vec<_>>(),
        vec!["pending"]
    );
}

#[test]
fn reminder_poll_alerts_only_when_a_reminder_first_becomes_due() {
    let mut app = test_app();
    let due = test_reminder("due", crate::client::ReminderStatus::Pending);

    app.apply_reminder_poll(vec![due.clone()]);
    assert_eq!(
        app.attention_notice.as_deref(),
        Some("1 reminder is due — press L to open reminders")
    );

    app.attention_notice = None;
    app.apply_reminder_poll(vec![due]);
    assert_eq!(app.attention_notice, None);
}

#[test]
fn followed_thread_reply_alert_ignores_active_thread_and_signing_identity() {
    let mut app = test_app();
    let own_pubkey = set_test_identity(&mut app);
    let workspace_id = app.active_workspace_id().to_string();
    app.workspace_config
        .thread_follows
        .entry(workspace_id)
        .or_default()
        .insert("thread-1".to_string(), 1);
    let reply = TuiMessageView {
        id: "reply-1".to_string(),
        pubkey: "other".to_string(),
        thread_root_id: Some("thread-1".to_string()),
        ..TuiMessageView::default()
    };

    app.signal_followed_thread_reply(&reply);
    assert_eq!(
        app.attention_notice.as_deref(),
        Some("New reply in followed thread thread-1")
    );

    app.attention_notice = None;
    app.thread_root = Some("thread-1".to_string());
    app.signal_followed_thread_reply(&reply);
    assert_eq!(app.attention_notice, None);

    app.thread_root = None;
    app.signal_followed_thread_reply(&TuiMessageView {
        pubkey: own_pubkey,
        ..reply
    });
    assert_eq!(app.attention_notice, None);
}

#[test]
fn navigation_tracking_ignores_transient_overlays() {
    let mut app = test_app();
    app.track_navigation();
    app.focus = Focus::Profile;
    app.track_navigation();
    assert_eq!(app.nav_back.len(), 1);
    assert_eq!(app.nav_current.focus, Focus::Profile);

    app.focus = Focus::CommandPalette;
    app.track_navigation();
    assert_eq!(app.nav_back.len(), 1);
    assert_eq!(app.nav_current.focus, Focus::Profile);

    app.focus = Focus::Pairing;
    app.track_navigation();
    assert_eq!(app.nav_back.len(), 1);
    assert_eq!(app.nav_current.focus, Focus::Profile);
}

#[test]
fn local_read_state_tracks_frontier_and_manual_unread() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.messages = vec![Message {
        id: "event-1".to_string(),
        created_at: 42,
        ..Message::default()
    }];

    app.remember_latest_message_for("one");
    assert!(app.channel_has_unread("one"));

    app.mark_channel_read_at("one", 42);
    assert!(!app.channel_has_unread("one"));

    app.mark_channel_unread("one");
    assert!(app.channel_has_unread("one"));

    app.mark_channel_read_at("one", 42);
    assert!(!app.channel_has_unread("one"));
}

#[test]
fn unread_count_marks_channel_unread_and_clears_when_read() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.channel_unread_counts.insert("one".to_string(), 3);

    assert_eq!(app.channel_unread_count("one"), Some(3));
    assert!(app.channel_has_unread("one"));

    app.mark_channel_read_at("one", 42);

    assert_eq!(app.channel_unread_count("one"), None);
    assert!(!app.channel_has_unread("one"));
}

#[test]
fn unread_boundary_uses_the_frontier_captured_before_open_marks_read() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.active_channel_id = Some("one".to_string());
    app.messages = [5, 20, 30]
        .into_iter()
        .enumerate()
        .map(|(index, created_at)| Message {
            id: format!("event-{index}"),
            kind: 9,
            created_at,
            channel_id: "one".to_string(),
            ..Message::default()
        })
        .collect();
    let workspace_id = app.active_workspace_id().to_string();
    app.workspace_config
        .read_frontiers
        .entry(workspace_id)
        .or_default()
        .insert("one".to_string(), 10);

    app.begin_unread_session("one", None);
    app.mark_channel_read_at("one", 30);

    assert_eq!(app.first_unread_message_index(), Some(1));
}

#[test]
fn manual_unread_has_no_artificial_timeline_boundary() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.active_channel_id = Some("one".to_string());
    app.messages = vec![Message {
        id: "event-1".to_string(),
        kind: 9,
        created_at: 42,
        channel_id: "one".to_string(),
        ..Message::default()
    }];

    app.mark_channel_unread("one");
    app.begin_unread_session("one", None);

    assert_eq!(app.first_unread_message_index(), None);
}

#[test]
fn thread_unread_boundary_skips_the_thread_root() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.active_channel_id = Some("one".to_string());
    app.thread_root = Some("root".to_string());
    app.messages = vec![
        Message {
            id: "root".to_string(),
            kind: 9,
            created_at: 5,
            channel_id: "one".to_string(),
            ..Message::default()
        },
        Message {
            id: "reply-1".to_string(),
            kind: 9,
            created_at: 10,
            channel_id: "one".to_string(),
            thread_root_id: Some("root".to_string()),
            ..Message::default()
        },
        Message {
            id: "reply-2".to_string(),
            kind: 9,
            created_at: 20,
            channel_id: "one".to_string(),
            thread_root_id: Some("root".to_string()),
            ..Message::default()
        },
    ];
    let workspace_id = app.active_workspace_id().to_string();
    app.workspace_config
        .read_frontiers
        .entry(workspace_id)
        .or_default()
        .extend([
            ("one".to_string(), 5),
            ("thread:root".to_string(), 10),
            ("msg:reply-1".to_string(), 10),
        ]);

    app.begin_unread_session("one", Some("root"));
    let messages = app.messages.clone();
    app.mark_messages_read(&messages);

    assert_eq!(app.first_unread_message_index(), Some(2));
}

#[test]
fn loaded_huddle_start_does_not_mark_channel_unread() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.active_channel_id = Some("one".to_string());
    app.messages = vec![Message {
        id: "huddle".to_string(),
        kind: u64::from(KIND_HUDDLE_STARTED),
        content: r#"{"ephemeral_channel_id":"d43c7a38-d117-4c4d-8739-3726b41c3f59"}"#.to_string(),
        created_at: 42,
        channel_id: "one".to_string(),
        ..Message::default()
    }];
    app.remember_latest_message_for("one");

    assert!(!app.channel_has_unread("one"));
}

#[test]
fn create_channel_expiry_cycles_to_ttl_values() {
    let mut app = test_app();
    assert_eq!(app.new_channel_expiry.label(), "permanent");
    assert_eq!(app.new_channel_expiry.ttl_seconds(), None);

    app.cycle_new_channel_expiry();
    assert_eq!(app.new_channel_expiry.label(), "7 days");
    assert_eq!(app.new_channel_expiry.ttl_seconds(), Some(7 * 24 * 60 * 60));
}

#[test]
fn create_channel_join_policy_cycles_and_resets() {
    let mut app = test_app();
    assert_eq!(app.new_channel_join_policy.label(), "open");
    assert_eq!(app.new_channel_join_policy.join_role(), "member");

    app.cycle_new_channel_join_policy();
    assert_eq!(app.new_channel_join_policy.label(), "announce");
    assert_eq!(app.new_channel_join_policy.join_role(), "guest");

    app.cycle_new_channel_join_policy();
    assert_eq!(app.new_channel_join_policy.label(), "open");

    // The form resets to the default open policy, like the other fields.
    app.cycle_new_channel_join_policy();
    app.clear_new_channel_inputs();
    assert_eq!(app.new_channel_join_policy, NewChannelJoinPolicy::Open);
}

#[test]
fn create_channel_form_visits_join_policy_between_visibility_and_expiry() {
    let mut app = test_app();
    assert_eq!(app.new_channel_field, CreateChannelField::Name);
    app.next_create_channel_field();
    app.next_create_channel_field();
    assert_eq!(app.new_channel_field, CreateChannelField::Visibility);
    app.next_create_channel_field();
    assert_eq!(app.new_channel_field, CreateChannelField::JoinPolicy);
    app.next_create_channel_field();
    assert_eq!(app.new_channel_field, CreateChannelField::Expiry);
    app.previous_create_channel_field();
    assert_eq!(app.new_channel_field, CreateChannelField::JoinPolicy);
    app.previous_create_channel_field();
    assert_eq!(app.new_channel_field, CreateChannelField::Visibility);
}

#[test]
fn remote_read_state_advances_frontiers_and_clears_covered_manual_unread() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.channel_latest_seen.insert("one".to_string(), 100);
    app.mark_channel_unread("one");
    assert!(app.channel_has_unread("one"));

    let mut contexts = BTreeMap::new();
    contexts.insert("one".to_string(), 100);
    contexts.insert("thread:event-1".to_string(), 200);
    assert!(app.merge_remote_read_state(contexts));

    let frontiers = app
        .workspace_config
        .read_frontiers
        .get(app.active_workspace_id())
        .cloned()
        .unwrap_or_default();
    assert_eq!(frontiers.get("one").copied(), Some(100));
    assert_eq!(frontiers.get("thread:event-1").copied(), Some(200));
    assert!(!app.channel_has_unread("one"));

    let mut older_contexts = BTreeMap::new();
    older_contexts.insert("one".to_string(), 99);
    assert!(!app.merge_remote_read_state(older_contexts));
}

#[test]
fn read_state_preserves_per_thread_and_message_markers() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];

    let mut contexts = BTreeMap::new();
    contexts.insert("msg:event-1".to_string(), 42);
    contexts.insert("thread:event-1".to_string(), 99);
    assert!(app.merge_remote_read_state(contexts));

    let frontiers = app
        .workspace_config
        .read_frontiers
        .get(app.active_workspace_id())
        .cloned()
        .unwrap_or_default();
    assert_eq!(frontiers.get("msg:event-1").copied(), Some(42));
    assert_eq!(frontiers.get("thread:event-1").copied(), Some(99));

    let messages = vec![Message {
        id: "event-2".to_string(),
        created_at: 100,
        channel_id: "one".to_string(),
        thread_root_id: Some("event-1".to_string()),
        ..Message::default()
    }];
    assert!(app.mark_messages_read(&messages));
    let frontiers = app
        .workspace_config
        .read_frontiers
        .get(app.active_workspace_id())
        .cloned()
        .unwrap_or_default();
    assert_eq!(frontiers.get("msg:event-2").copied(), Some(100));
    assert_eq!(frontiers.get("thread:event-1").copied(), Some(100));
}

#[test]
fn thread_unread_uses_channel_and_thread_read_frontiers() {
    let mut app = test_app();
    app.thread_summaries.insert(
        "root".to_string(),
        ThreadSummary {
            reply_count: 2,
            descendant_count: 2,
            last_reply_at: Some(100),
        },
    );

    assert!(app.thread_has_unread("one", "root"));

    let workspace_id = app.active_workspace_id().to_string();
    app.workspace_config
        .read_frontiers
        .entry(workspace_id.clone())
        .or_default()
        .insert("thread:root".to_string(), 100);
    assert!(!app.thread_has_unread("one", "root"));

    app.workspace_config
        .read_frontiers
        .get_mut(&workspace_id)
        .expect("workspace read frontiers")
        .insert("thread:root".to_string(), 50);
    app.workspace_config
        .read_frontiers
        .get_mut(&workspace_id)
        .expect("workspace read frontiers")
        .insert("one".to_string(), 100);
    assert!(!app.thread_has_unread("one", "root"));
}

#[test]
fn loaded_channel_unread_uses_message_and_thread_frontiers() {
    let mut app = test_app();
    app.channels = vec![test_channel("one", "one")];
    app.active_channel_id = Some("one".to_string());
    app.messages = vec![
        Message {
            id: "root".to_string(),
            created_at: 10,
            channel_id: "one".to_string(),
            ..Message::default()
        },
        Message {
            id: "reply".to_string(),
            created_at: 20,
            channel_id: "one".to_string(),
            thread_root_id: Some("root".to_string()),
            ..Message::default()
        },
    ];
    app.remember_latest_message_for("one");
    assert!(app.channel_has_unread("one"));

    app.merge_remote_read_state(BTreeMap::from([("thread:root".to_string(), 20)]));
    assert!(!app.channel_has_unread("one"));

    app.messages.push(Message {
        id: "later".to_string(),
        created_at: 30,
        channel_id: "one".to_string(),
        thread_root_id: Some("root".to_string()),
        ..Message::default()
    });
    app.remember_latest_message_for("one");
    assert!(app.channel_has_unread("one"));

    app.merge_remote_read_state(BTreeMap::from([("msg:later".to_string(), 30)]));
    assert!(!app.channel_has_unread("one"));
}

#[test]
fn timeline_merge_dedupes_updates_and_sorts_by_created_at() {
    let mut messages = vec![
        Message {
            id: "later".to_string(),
            content: "later".to_string(),
            created_at: 20,
            ..Message::default()
        },
        Message {
            id: "edit-me".to_string(),
            content: "old".to_string(),
            created_at: 10,
            ..Message::default()
        },
    ];

    assert!(merge_timeline_messages(
        &mut messages,
        vec![
            Message {
                id: "edit-me".to_string(),
                content: "new".to_string(),
                created_at: 10,
                ..Message::default()
            },
            Message {
                id: "middle".to_string(),
                content: "middle".to_string(),
                created_at: 15,
                ..Message::default()
            },
        ],
    ));

    assert_eq!(
        messages
            .iter()
            .map(|message| (message.id.as_str(), message.content.as_str()))
            .collect::<Vec<_>>(),
        vec![("edit-me", "new"), ("middle", "middle"), ("later", "later")]
    );
    assert!(!merge_timeline_messages(
        &mut messages,
        Vec::<Message>::new()
    ));
}

#[test]
fn active_live_channel_target_uses_workspace_relay_and_latest_seen() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.channel_latest_seen
        .insert(app.channels[0].id.clone(), 42);

    assert_eq!(
        app.active_live_channel_target(),
        Some(LiveChannelTarget {
            relay_url: "http://localhost:3000".to_string(),
            channel_id: "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string(),
            presence_pubkeys: Vec::new(),
            since: Some(41),
        })
    );

    app.thread_summaries.insert(
        "root".to_string(),
        ThreadSummary {
            last_reply_at: Some(50),
            ..ThreadSummary::default()
        },
    );
    assert_eq!(app.active_live_channel_target().unwrap().since, Some(49));
}

#[test]
fn live_presence_pubkeys_include_visible_users_once() {
    let mut app = test_app();
    app.contacts = vec![
        Contact {
            pubkey: "b".to_string(),
            ..Contact::default()
        },
        Contact {
            pubkey: "a".to_string(),
            ..Contact::default()
        },
    ];
    app.channel_members = vec![ChannelMember {
        pubkey: "b".to_string(),
        role: "member".to_string(),
    }];
    app.viewed_profile = Some(UserProfile {
        pubkey: "c".to_string(),
        ..UserProfile::default()
    });

    assert_eq!(app.live_presence_pubkeys(), vec!["a", "b", "c"]);
}

#[tokio::test]
async fn live_message_merges_active_channel_timeline() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.messages = vec![Message {
        id: "older".to_string(),
        content: "older".to_string(),
        created_at: 10,
        channel_id: app.channels[0].id.clone(),
        ..Message::default()
    }];
    app.selected_message = 0;

    assert!(app.apply_live_message(TuiMessageView {
        id: "newer".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "newer".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: None,
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(
        app.messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["older", "newer"]
    );
    assert_eq!(app.selected_message, 1);
    assert_eq!(
        app.channel_latest_seen.get(&app.channels[0].id).copied(),
        Some(20)
    );
    assert_eq!(app.channel_unread_count(&app.channels[0].id), Some(1));
}

#[tokio::test]
async fn live_message_from_signing_identity_does_not_increment_unread_count() {
    let mut app = test_app();
    let own_pubkey = set_test_identity(&mut app);
    let channel_id = "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string();
    app.channels = vec![test_channel(&channel_id, "general")];
    app.begin_unread_session(&channel_id, None);

    assert!(app.apply_live_message(TuiMessageView {
        id: "mobile-message".to_string(),
        pubkey: own_pubkey,
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "sent from mobile".to_string(),
        created_at: 20,
        channel_id: channel_id.clone(),
        ..TuiMessageView::default()
    }));

    assert_eq!(app.messages.len(), 1);
    assert_eq!(app.messages[0].id, "mobile-message");
    assert_eq!(app.channel_unread_count(&channel_id), None);
    assert!(!app.channel_has_unread(&channel_id));
    assert_eq!(app.first_unread_message_index(), None);
}

#[tokio::test]
async fn live_huddle_start_merges_without_incrementing_unread_count() {
    let mut app = test_app();
    let channel_id = "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string();
    app.channels = vec![test_channel(&channel_id, "general")];

    assert!(app.apply_live_message(TuiMessageView {
        id: "huddle".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_HUDDLE_STARTED),
        content: r#"{"ephemeral_channel_id":"d43c7a38-d117-4c4d-8739-3726b41c3f59"}"#.to_string(),
        created_at: 20,
        channel_id: channel_id.clone(),
        ..TuiMessageView::default()
    }));

    assert_eq!(app.messages.len(), 1);
    assert_eq!(app.messages[0].kind, u64::from(KIND_HUDDLE_STARTED));
    assert!(!app.channel_latest_seen.contains_key(&channel_id));
    assert_eq!(app.channel_unread_count(&channel_id), None);
    assert!(!app.channel_has_unread(&channel_id));
}

#[tokio::test]
async fn live_thread_reply_updates_sidebar_count_and_thread_summary() {
    let mut app = test_app();
    let channel_id = "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string();
    app.channels = vec![test_channel(&channel_id, "general")];
    app.active_channel_id = Some(channel_id.clone());
    app.messages = vec![Message {
        id: "root".to_string(),
        channel_id: channel_id.clone(),
        created_at: 10,
        ..Message::default()
    }];
    app.thread_summaries.insert(
        "root".to_string(),
        ThreadSummary {
            reply_count: 1,
            descendant_count: 1,
            last_reply_at: Some(11),
        },
    );
    app.channel_snapshot_cache.insert(
        channel_id.clone(),
        ChannelSnapshot {
            summaries: app.thread_summaries.clone(),
            ..ChannelSnapshot::default()
        },
    );

    let reply = TuiMessageView {
        id: "reply".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "new reply".to_string(),
        created_at: 20,
        channel_id: channel_id.clone(),
        thread_root_id: Some("root".to_string()),
        edited_at: None,
        edit_event_id: None,
    };
    assert!(app.apply_live_message(reply.clone()));
    assert!(
        !app.apply_live_message(reply),
        "inclusive live replay must not increment the reply badge twice"
    );

    assert_eq!(app.messages.len(), 1, "reply stays out of channel rows");
    assert_eq!(app.channel_unread_count(&channel_id), Some(1));
    assert_eq!(
        app.thread_summaries.get("root"),
        Some(&ThreadSummary {
            reply_count: 2,
            descendant_count: 2,
            last_reply_at: Some(20),
        })
    );
    assert_eq!(
        app.channel_snapshot_cache[&channel_id]
            .summaries
            .get("root"),
        app.thread_summaries.get("root"),
        "cached channel paint must retain the live reply count"
    );
    assert!(app.thread_has_unread(&channel_id, "root"));
}

#[tokio::test]
async fn summarized_live_reply_replay_does_not_overcount() {
    let mut app = test_app();
    let channel_id = "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string();
    app.channels = vec![test_channel(&channel_id, "general")];
    app.active_channel_id = Some(channel_id.clone());
    app.messages = vec![Message {
        id: "root".to_string(),
        channel_id: channel_id.clone(),
        created_at: 10,
        ..Message::default()
    }];
    app.thread_summaries.insert(
        "root".to_string(),
        ThreadSummary {
            reply_count: 2,
            descendant_count: 2,
            last_reply_at: Some(30),
        },
    );

    assert!(!app.apply_live_message(TuiMessageView {
        id: "already-summarized-reply".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "replayed reply".to_string(),
        created_at: 30,
        channel_id: channel_id.clone(),
        thread_root_id: Some("root".to_string()),
        ..TuiMessageView::default()
    }));

    assert_eq!(app.thread_summaries["root"].reply_count, 2);
    assert_eq!(app.channel_unread_count(&channel_id), None);
    assert_eq!(app.channel_latest_seen[&channel_id], 30);
}

#[tokio::test]
async fn live_thread_reply_from_signing_identity_updates_summary_without_unread_count() {
    let mut app = test_app();
    let own_pubkey = set_test_identity(&mut app);
    let channel_id = "9ba26a41-91b9-4c57-83a9-08afd46330d2".to_string();
    app.channels = vec![test_channel(&channel_id, "general")];
    app.active_channel_id = Some(channel_id.clone());
    app.window_active = true;
    app.messages = vec![Message {
        id: "root".to_string(),
        channel_id: channel_id.clone(),
        created_at: 10,
        ..Message::default()
    }];
    app.thread_summaries.insert(
        "root".to_string(),
        ThreadSummary {
            reply_count: 1,
            descendant_count: 1,
            last_reply_at: Some(11),
        },
    );

    assert!(app.apply_live_message(TuiMessageView {
        id: "mobile-reply".to_string(),
        pubkey: own_pubkey,
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "sent from mobile".to_string(),
        created_at: 20,
        channel_id: channel_id.clone(),
        thread_root_id: Some("root".to_string()),
        ..TuiMessageView::default()
    }));

    assert_eq!(app.channel_unread_count(&channel_id), None);
    assert_eq!(
        app.thread_summaries.get("root"),
        Some(&ThreadSummary {
            reply_count: 2,
            descendant_count: 2,
            last_reply_at: Some(20),
        })
    );
}

#[tokio::test]
async fn live_message_preserves_selected_history_message() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.messages = vec![
        Message {
            id: "older".to_string(),
            content: "older".to_string(),
            created_at: 10,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
        Message {
            id: "selected".to_string(),
            content: "selected".to_string(),
            created_at: 20,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
        Message {
            id: "latest".to_string(),
            content: "latest".to_string(),
            created_at: 30,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
    ];
    app.selected_message = 1;

    assert!(app.apply_live_message(TuiMessageView {
        id: "newer".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "newer".to_string(),
        created_at: 40,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: None,
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(
        app.messages
            .get(app.selected_message)
            .map(|message| message.id.as_str()),
        Some("selected")
    );
}

#[tokio::test]
async fn live_message_update_preserves_detail_scroll_for_same_selected_message() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.messages = vec![Message {
        id: "selected".to_string(),
        content: "before".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        ..Message::default()
    }];
    app.selected_message = 0;
    app.message_detail_scroll = 24;

    assert!(app.apply_live_message(TuiMessageView {
        id: "selected".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "after".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: None,
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(app.selected_message, 0);
    assert_eq!(app.message_detail_scroll, 24);
}

#[tokio::test]
async fn live_message_append_resets_detail_scroll_when_following_latest() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.messages = vec![Message {
        id: "older".to_string(),
        content: "older".to_string(),
        created_at: 10,
        channel_id: app.channels[0].id.clone(),
        ..Message::default()
    }];
    app.selected_message = 0;
    app.message_detail_scroll = 24;

    assert!(app.apply_live_message(TuiMessageView {
        id: "newer".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "newer".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: None,
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(
        app.messages
            .get(app.selected_message)
            .map(|message| message.id.as_str()),
        Some("newer")
    );
    assert_eq!(app.message_detail_scroll, 0);
}

#[tokio::test]
async fn live_message_does_not_append_unrelated_channel_message_while_thread_open() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.thread_root = Some("root".to_string());
    app.messages = vec![
        Message {
            id: "root".to_string(),
            content: "root".to_string(),
            created_at: 10,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
        Message {
            id: "reply".to_string(),
            content: "reply".to_string(),
            created_at: 20,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
    ];

    assert!(!app.apply_live_message(TuiMessageView {
        id: "other-top-level".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "other".to_string(),
        created_at: 30,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: None,
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(
        app.messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["root", "reply"]
    );
}

#[tokio::test]
async fn live_message_updates_existing_message_while_thread_open() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.thread_root = Some("root".to_string());
    app.messages = vec![Message {
        id: "reply".to_string(),
        content: "before".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        ..Message::default()
    }];

    assert!(app.apply_live_message(TuiMessageView {
        id: "reply".to_string(),
        pubkey: "author".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        content: "after".to_string(),
        created_at: 20,
        channel_id: app.channels[0].id.clone(),
        thread_root_id: Some("root".to_string()),
        edited_at: None,
        edit_event_id: None,
    }));

    assert_eq!(app.messages[0].content, "after");
}

#[tokio::test]
async fn live_message_ignores_inactive_channel_and_non_timeline_kind() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];

    assert!(!app.apply_live_message(TuiMessageView {
        id: "other".to_string(),
        kind: u64::from(KIND_STREAM_MESSAGE),
        channel_id: "bc768704-0733-43c5-b9f6-ac1ff3731eb9".to_string(),
        ..TuiMessageView::default()
    }));
    assert!(!app.apply_live_message(TuiMessageView {
        id: "reaction".to_string(),
        kind: 7,
        channel_id: app.channels[0].id.clone(),
        ..TuiMessageView::default()
    }));
    assert!(app.messages.is_empty());
}

#[tokio::test]
async fn opening_message_inside_thread_keeps_existing_thread_root() {
    let mut app = test_app();
    app.channels = vec![test_channel(
        "9ba26a41-91b9-4c57-83a9-08afd46330d2",
        "general",
    )];
    app.thread_root = Some("root".to_string());
    app.timeline_mode = TimelineMode::Channel;
    app.messages = vec![
        Message {
            id: "root".to_string(),
            content: "root".to_string(),
            created_at: 10,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
        Message {
            id: "reply".to_string(),
            content: "reply".to_string(),
            created_at: 20,
            channel_id: app.channels[0].id.clone(),
            ..Message::default()
        },
    ];
    app.selected_message = 1;

    app.open_selected_thread().await;

    assert_eq!(app.thread_root.as_deref(), Some("root"));
    assert_eq!(
        app.messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["root", "reply"]
    );
}

#[test]
fn selected_reply_opens_its_thread_root() {
    let reply = Message {
        id: "reply".to_string(),
        thread_root_id: Some("root".to_string()),
        ..Message::default()
    };
    let root = Message {
        id: "root".to_string(),
        thread_root_id: None,
        ..Message::default()
    };

    assert_eq!(super::timeline::thread_root_for_message(&reply), "root");
    assert_eq!(super::timeline::thread_root_for_message(&root), "root");
}

#[test]
fn local_channel_preferences_track_starred_and_muted_ids() {
    let mut app = test_app();

    app.set_local_channel_preference(ChannelPreferenceKind::Stars, "one", true);
    app.set_local_channel_preference(ChannelPreferenceKind::Mutes, "two", true);

    assert!(app.channel_is_starred("one"));
    assert!(!app.channel_is_starred("two"));
    assert!(app.channel_is_muted("two"));

    app.set_local_channel_preference(ChannelPreferenceKind::Stars, "one", false);
    app.set_local_channel_preference(ChannelPreferenceKind::Mutes, "two", false);

    assert!(!app.channel_is_starred("one"));
    assert!(!app.channel_is_muted("two"));
}

#[test]
fn channel_section_name_uses_assignments_and_sections() {
    let mut app = test_app();
    app.channel_sections = vec![ChannelSection {
        id: "core".to_string(),
        name: "Core Work".to_string(),
        order: 0,
    }];
    app.channel_section_assignments =
        BTreeMap::from([("channel-1".to_string(), "core".to_string())]);

    assert_eq!(app.channel_section_name("channel-1"), Some("Core Work"));
    assert_eq!(app.channel_section_name("channel-2"), None);

    app.channel_section_assignments
        .insert("channel-3".to_string(), "missing".to_string());
    assert_eq!(app.channel_section_name("channel-3"), None);
}

#[test]
fn workspace_view_reset_clears_workspace_scoped_state() {
    let mut app = test_app();
    app.channels = vec![test_channel("channel-1", "general")];
    app.joined_channel_ids.insert("channel-1".into());
    app.messages = vec![Message {
        id: "event-1".to_string(),
        content: "hello".to_string(),
        created_at: 42,
        ..Message::default()
    }];
    app.feed = app.messages.clone();
    app.search_results = app.messages.clone();
    app.channel_latest_seen.insert("channel-1".into(), 42);
    app.starred_channel_ids.insert("channel-1".into());
    app.muted_channel_ids.insert("channel-1".into());
    app.channel_sections = vec![ChannelSection {
        id: "section-1".into(),
        name: "Core Work".into(),
        order: 0,
    }];
    app.channel_section_assignments
        .insert("channel-1".into(), "section-1".into());
    app.thread_root = Some("event-1".into());
    app.timeline_mode = TimelineMode::Search;
    app.composer = "draft".into();

    app.reset_workspace_view_state();

    assert!(app.channels.is_empty());
    assert!(app.joined_channel_ids.is_empty());
    assert!(app.messages.is_empty());
    assert!(app.feed.is_empty());
    assert!(app.search_results.is_empty());
    assert!(app.channel_latest_seen.is_empty());
    assert!(app.starred_channel_ids.is_empty());
    assert!(app.muted_channel_ids.is_empty());
    assert!(app.channel_sections.is_empty());
    assert!(app.channel_section_assignments.is_empty());
    assert!(app.thread_root.is_none());
    assert_eq!(app.timeline_mode, TimelineMode::Channel);
    assert!(app.composer.is_empty());
}

#[test]
fn resolve_section_input_matches_id_or_name() {
    let mut app = test_app();
    app.channel_sections = vec![ChannelSection {
        id: "core".to_string(),
        name: "Core Work".to_string(),
        order: 0,
    }];

    assert_eq!(
        app.resolve_section_input("core").map(|section| section.id),
        Some("core".to_string())
    );
    assert_eq!(
        app.resolve_section_input("core work")
            .map(|section| section.name),
        Some("Core Work".to_string())
    );
    assert!(app.resolve_section_input("missing").is_none());
}

#[test]
fn parse_contact_input_accepts_relay_and_petname() {
    assert_eq!(
        parse_contact_input(&format!(
            "{} wss://relay.example Ada Lovelace",
            "a".repeat(64)
        )),
        Some(Contact {
            pubkey: "a".repeat(64),
            relay_url: "wss://relay.example".to_string(),
            petname: "Ada Lovelace".to_string(),
        })
    );
}

#[test]
fn parse_contact_input_accepts_petname_without_relay() {
    assert_eq!(
        parse_contact_input(&format!("{} Ada Lovelace", "a".repeat(64))),
        Some(Contact {
            pubkey: "a".repeat(64),
            relay_url: String::new(),
            petname: "Ada Lovelace".to_string(),
        })
    );
}

#[test]
fn parse_agent_allowlist_splits_commas_and_whitespace() {
    assert_eq!(
        parse_agent_allowlist("abc, def\n ghi"),
        vec!["abc".to_string(), "def".to_string(), "ghi".to_string()]
    );
}

#[test]
fn parse_note_tags_splits_commas_and_whitespace() {
    assert_eq!(
        parse_note_tags("release, changelog docs"),
        vec![
            "release".to_string(),
            "changelog".to_string(),
            "docs".to_string()
        ]
    );
}

#[test]
fn parse_attachment_paths_splits_whitespace() {
    assert_eq!(
        parse_attachment_paths("/tmp/a.png\n/tmp/b.jpg"),
        vec!["/tmp/a.png".to_string(), "/tmp/b.jpg".to_string()]
    );
}

#[test]
fn is_hex64_accepts_only_hex_pubkeys() {
    assert!(is_hex64(&"a".repeat(64)));
    assert!(!is_hex64(&"g".repeat(64)));
    assert!(!is_hex64(&"a".repeat(63)));
}

#[tokio::test]
#[ignore = "requires BUZZ_TUI_LIVE_SMOKE=1, a running relay, and direct relay auth"]
async fn live_relay_smoke_exercises_tui_paths() {
    if std::env::var("BUZZ_TUI_LIVE_SMOKE").ok().as_deref() != Some("1") {
        eprintln!("set BUZZ_TUI_LIVE_SMOKE=1 to run the live relay smoke test");
        return;
    }

    use crate::live::{LiveChannelTarget, LiveEvent, LiveRuntime};
    use crate::workspace::WorkspaceConfig;
    use nostr::{Keys, ToBech32};
    use tokio::sync::mpsc;
    use tokio::time::{timeout, Duration};

    let relay = std::env::var("BUZZ_TUI_SMOKE_RELAY")
        .unwrap_or_else(|_| "http://localhost:3030".to_string());
    let keys = Keys::generate();
    let private_key = keys.secret_key().to_bech32().unwrap();
    let cli = BuzzCli::new(relay.clone(), Some(private_key.clone()), None);
    let client =
        TuiRelayClient::new(relay.clone(), &private_key, None).expect("direct relay client");

    let suffix = format!("{}-{}", std::process::id(), now_seconds());
    let channel = client
        .create_channel(&CreateChannelOptions {
            name: format!("tui-smoke-{suffix}"),
            channel_type: "stream".to_string(),
            visibility: "open".to_string(),
            join_policy: "member".to_string(),
            description: "buzz-tui live smoke".to_string(),
            ttl: None,
        })
        .await
        .expect("create smoke channel");
    let channel_id = channel
        .get("channel_id")
        .and_then(serde_json::Value::as_str)
        .expect("channel id")
        .to_string();

    let first = client
        .send_channel_message_with_files(
            &channel_id,
            ChannelMessageSurface::Stream,
            "hello from tui live smoke",
            &[],
            None,
            &[],
        )
        .await
        .expect("send first smoke message");
    let first_event_id = first
        .get("event_id")
        .and_then(serde_json::Value::as_str)
        .expect("first event id")
        .to_string();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut live = LiveRuntime::new(Some(private_key.clone()), None, tx);
    live.sync_active_channel(Some(LiveChannelTarget {
        relay_url: relay.clone(),
        channel_id: channel_id.clone(),
        presence_pubkeys: Vec::new(),
        since: Some(now_seconds().saturating_sub(1)),
    }));
    tokio::time::sleep(Duration::from_millis(250)).await;

    let live_send = client
        .send_channel_message_with_files(
            &channel_id,
            ChannelMessageSurface::Stream,
            "live delivery without refresh",
            &[],
            None,
            &[],
        )
        .await
        .expect("send live smoke message");
    let live_event_id = live_send
        .get("event_id")
        .and_then(serde_json::Value::as_str)
        .expect("live event id")
        .to_string();

    let live_message = timeout(Duration::from_secs(10), async {
        loop {
            match rx.recv().await.expect("live event").event {
                LiveEvent::Message(message) if message.id == live_event_id => break message,
                LiveEvent::Error(error) => panic!("live runtime error: {error}"),
                _ => {}
            }
        }
    })
    .await
    .expect("live message without manual refresh");
    assert_eq!(live_message.content, "live delivery without refresh");
    live.stop();

    let temp_dir = std::env::temp_dir().join(format!("buzz-tui-live-smoke-{suffix}"));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let acp_script = temp_dir.join("sleep-acp.sh");
    std::fs::write(&acp_script, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&acp_script).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&acp_script, permissions).unwrap();
    }

    let managed_runtime = test_managed_runtime("managed-smoke", "Managed Smoke");
    let mut runtime_keys = BTreeMap::new();
    runtime_keys.insert("managed-smoke".to_string(), private_key.clone());
    let acp = AcpSupervisor::new(AcpSupervisorConfig {
        acp_binary: acp_script.display().to_string(),
        relay_url: crate::client::relay_http_to_ws_url(&relay),
        runtimes: vec![managed_runtime],
        default_private_key: Some(private_key.clone()),
        default_auth_tag: None,
        default_agent_owner: None,
        runtime_private_keys: runtime_keys,
        runtime_auth_tags: BTreeMap::new(),
        mcp_command: String::new(),
    });

    let workspace_store = temp_dir.join("workspaces.json");
    let mut app = App::new(AppConfig {
        cli: cli.clone(),
        acp,
        acp_binary: acp_script.display().to_string(),
        startup_notice: None,
        managed_agent_store: ManagedAgentStore::default(),
        managed_agent_store_path: temp_dir.join("agents.json"),
        workspace_config: WorkspaceConfig::with_default(&relay),
        workspace_store_path: workspace_store,
        identity_store: IdentityStore::new(temp_dir.join("identity.key")),
        identity_from_env: false,
    });

    app.refresh().await;
    app.selected_channel = app
        .channels
        .iter()
        .position(|channel| channel.id == channel_id)
        .expect("created channel visible in sidebar");
    app.load_selected_channel().await;
    app.refresh_active().await;
    app.selected_message = app
        .messages
        .iter()
        .position(|message| message.id == first_event_id)
        .expect("first smoke message visible in timeline");

    app.open_selected_thread().await;
    assert_eq!(app.thread_root.as_deref(), Some(first_event_id.as_str()));

    app.focus = Focus::Sidebar;
    app.thread_root = None;
    app.thread_context = None;
    app.timeline_mode = TimelineMode::Channel;
    app.mark_channel_unread(&channel_id);
    assert!(app.channel_has_unread(&channel_id));
    app.toggle_selected_channel_read_marker().await;
    assert!(
        !app.channel_has_unread(&channel_id),
        "channel should be read"
    );

    app.toggle_selected_channel_star().await;
    assert!(app.channel_is_starred(&channel_id));
    app.toggle_selected_channel_mute().await;
    assert!(app.channel_is_muted(&channel_id));

    let new_workspace_id = app
        .workspace_config
        .add_workspace("smoke workspace", &relay)
        .expect("add smoke workspace");
    app.apply_workspace_session(
        new_workspace_id.clone(),
        cli.clone(),
        AcpSupervisor::new(AcpSupervisorConfig {
            acp_binary: acp_script.display().to_string(),
            relay_url: crate::client::relay_http_to_ws_url(&relay),
            runtimes: Vec::new(),
            default_private_key: Some(private_key.clone()),
            default_auth_tag: None,
            default_agent_owner: None,
            runtime_private_keys: BTreeMap::new(),
            runtime_auth_tags: BTreeMap::new(),
            mcp_command: String::new(),
        }),
        None,
    )
    .await;
    assert_eq!(app.workspace_config.active_id, new_workspace_id);

    let mut runtime_keys = BTreeMap::new();
    runtime_keys.insert("managed-smoke".to_string(), private_key.clone());
    app.acp = AcpSupervisor::new(AcpSupervisorConfig {
        acp_binary: acp_script.display().to_string(),
        relay_url: crate::client::relay_http_to_ws_url(&relay),
        runtimes: vec![test_managed_runtime("managed-smoke", "Managed Smoke")],
        default_private_key: Some(private_key),
        default_auth_tag: None,
        default_agent_owner: None,
        runtime_private_keys: runtime_keys,
        runtime_auth_tags: BTreeMap::new(),
        mcp_command: String::new(),
    });
    app.selected_agent = 0;
    app.toggle_selected_agent().await;
    assert_eq!(
        app.acp.agent_at(0).map(|agent| agent.status),
        Some(AgentStatus::Running)
    );
    app.toggle_selected_agent().await;
    assert_eq!(
        app.acp.agent_at(0).map(|agent| agent.status),
        Some(AgentStatus::Stopped)
    );
}

#[test]
fn contacts_normalize_npub_before_upserting_against_hex_entries() {
    let key = Keys::generate().public_key();
    let contact =
        parse_contact_input(&format!("nostr:{} Alice", key.to_bech32().unwrap())).unwrap();
    assert_eq!(contact.pubkey, key.to_hex());
    assert_eq!(contact.petname, "Alice");
    assert!(parse_contact_input("invalid-key Alice").is_none());
}
