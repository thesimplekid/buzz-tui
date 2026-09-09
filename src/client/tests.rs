use super::*;

const WINDOW_CHANNEL: &str = "9ba26a41-91b9-4c57-83a9-08afd46330d2";

#[test]
fn message_projection_uses_current_buzz_thread_semantics() {
    let keys = Keys::generate();
    let root = "a".repeat(64);
    let reply = "b".repeat(64);
    for (tags, expected) in [
        (vec![vec!["e", root.as_str(), "", "root"]], None),
        (
            vec![
                vec!["e", "invalid", "", "reply"],
                vec!["e", reply.as_str(), "", "reply"],
            ],
            Some(reply.clone()),
        ),
        (
            vec![
                vec!["e", root.as_str(), "", "root"],
                vec!["e", reply.as_str(), "", "reply"],
            ],
            Some(root.clone()),
        ),
    ] {
        let event = EventBuilder::new(Kind::Custom(9), "body")
            .tags(tags.into_iter().map(|tag| Tag::parse(tag).unwrap()))
            .sign_with_keys(&keys)
            .unwrap();
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(
            TuiRelayClient::normalize_message_event(&event).thread_root_id,
            expected
        );
        assert_eq!(
            TuiRelayClient::normalize_message_value(&json)
                .unwrap()
                .thread_root_id,
            expected
        );
        assert_eq!(Message::from(&json).thread_root_id, expected);
    }
}

#[test]
fn pubkey_inputs_accept_npub_and_nostr_uri_and_reject_secrets() {
    let keys = Keys::generate();
    let npub = keys.public_key().to_bech32().unwrap();
    for input in [
        keys.public_key().to_hex(),
        npub.clone(),
        format!("nostr:{npub}"),
    ] {
        assert_eq!(parse_pubkey(&input, "pubkey").unwrap(), keys.public_key());
    }
    assert!(parse_pubkey(&keys.secret_key().to_bech32().unwrap(), "pubkey").is_err());
}

#[test]
fn job_events_are_visible_in_live_and_historical_timelines() {
    let filter = TuiRelayClient::channel_messages_filter(Uuid::new_v4(), None);
    let filter = serde_json::to_value(filter).unwrap();
    for kind in 43001..=43006 {
        assert!(is_timeline_message_kind(kind));
        assert!(filter["kinds"].as_array().unwrap().contains(&json!(kind)));
    }
}

#[test]
fn local_relay_submission_errors_are_not_builder_errors() {
    let error = relay_submission_error(
        "delivery is unknown: relay returned HTTP 503: no available server".to_string(),
    );

    assert!(matches!(&error, RelayClientError::RelaySubmission(_)));
    assert_eq!(
        error.to_string(),
        "relay submission failed: delivery is unknown: relay returned HTTP 503: no available server"
    );
}

fn window_response(bounds_d: &str, bounds_content: &str) -> Value {
    json!([
        {
            "id": "root-1",
            "kind": 9,
            "pubkey": "author-1",
            "content": "top level",
            "created_at": 100,
            "tags": [["h", WINDOW_CHANNEL]],
        },
        {
            "kind": 39005,
            "pubkey": "relay",
            "created_at": 101,
            "content": "{\"reply_count\":2,\"descendant_count\":3,\"last_reply_at\":100}",
            "tags": [["e", "root-1"], ["d", "root-1"], ["h", WINDOW_CHANNEL]],
        },
        {
            "kind": 39006,
            "pubkey": "relay",
            "created_at": 101,
            "content": bounds_content,
            "tags": [["d", bounds_d], ["h", WINDOW_CHANNEL]],
        },
    ])
}

#[test]
fn parses_channel_window_rows_summaries_and_bounds() {
    let value = window_response(
        &format!("{WINDOW_CHANNEL}:head"),
        "{\"has_more\":true,\"next_cursor\":{\"created_at\":90,\"id\":\"older-id\"}}",
    );

    let page = parse_channel_window_response(&value, WINDOW_CHANNEL, None);

    assert!(page.valid);
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0].id, "root-1");
    let summary = page.summaries.get("root-1").expect("summary for root");
    assert_eq!(summary.reply_count, 2);
    assert_eq!(summary.descendant_count, 3);
    assert!(page.has_more);
    assert_eq!(
        page.next_cursor,
        Some(WindowCursor {
            created_at: 90,
            id: "older-id".to_string(),
        })
    );
}

#[test]
fn channel_window_without_valid_bounds_is_downgrade_signal() {
    // Wrong d-tag (doesn't echo the request cursor) → structural failure.
    let value = window_response(
        "some-other-channel:head",
        "{\"has_more\":false,\"next_cursor\":null}",
    );
    let page = parse_channel_window_response(&value, WINDOW_CHANNEL, None);
    assert!(!page.valid);

    // Inconsistent has_more/next_cursor → structural failure.
    let value = window_response(
        &format!("{WINDOW_CHANNEL}:head"),
        "{\"has_more\":true,\"next_cursor\":null}",
    );
    let page = parse_channel_window_response(&value, WINDOW_CHANNEL, None);
    assert!(!page.valid);
}

#[test]
fn channel_window_continuation_bounds_echo_composite_cursor() {
    let cursor = WindowCursor {
        created_at: 90,
        id: "older-id".to_string(),
    };
    let value = window_response(
        &format!("{WINDOW_CHANNEL}:90:older-id"),
        "{\"has_more\":false,\"next_cursor\":null}",
    );

    let page = parse_channel_window_response(&value, WINDOW_CHANNEL, Some(&cursor));

    assert!(page.valid);
    assert!(!page.has_more);
    assert_eq!(page.next_cursor, None);
}

#[test]
fn channel_window_filter_uses_composite_cursor_and_extensions() {
    let cursor = WindowCursor {
        created_at: 90,
        id: "older-id".to_string(),
    };
    let filter = TuiRelayClient::channel_window_filter(WINDOW_CHANNEL, 50, Some(&cursor));
    assert_eq!(filter["top_level"], json!(true));
    assert_eq!(filter["include_summaries"], json!(true));
    assert_eq!(filter["until"], json!(90));
    assert_eq!(filter["before_id"], json!("older-id"));
    assert_eq!(filter["#h"], json!([WINDOW_CHANNEL]));

    let head = TuiRelayClient::channel_window_filter(WINDOW_CHANNEL, 50, None);
    assert!(head.get("until").is_none());
    assert!(head.get("before_id").is_none());
}

fn client() -> TuiRelayClient {
    let keys = Keys::generate();
    let owner = Keys::generate();
    let auth_tag =
        buzz_sdk::nip_oa::compute_auth_tag(&owner, &keys.public_key(), "kind=9").unwrap();
    TuiRelayClient::new(
        "http://localhost:3000",
        &keys.secret_key().to_bech32().unwrap(),
        Some(auth_tag),
    )
    .unwrap()
}

fn agent_profile_event(content: &str) -> Event {
    client()
        .sign_event(EventBuilder::new(
            Kind::Custom(KIND_AGENT_PROFILE as u16),
            content,
        ))
        .unwrap()
}

fn managed_agent_event(d_tag: &str, content: &str) -> Event {
    client()
        .sign_event(
            EventBuilder::new(Kind::Custom(KIND_MANAGED_AGENT as u16), content)
                .tags([Tag::parse(["d", d_tag]).unwrap()]),
        )
        .unwrap()
}

fn reminder_content() -> ReminderContent {
    ReminderContent {
        target: Some(ReminderTarget {
            event_id: "event-1".to_string(),
            channel_id: "channel-1".to_string(),
            preview: "hello".to_string(),
            author_pubkey: "author-1".to_string(),
        }),
        note: Some("note".to_string()),
        status: ReminderStatus::Pending,
    }
}

fn reminder(id: &str, not_before: Option<u64>, status: ReminderStatus) -> Reminder {
    let mut content = reminder_content();
    content.status = status;
    Reminder {
        id: id.to_string(),
        not_before,
        content,
        created_at: 10,
        event_id: format!("event-{id}"),
    }
}

#[test]
fn parses_nip11_max_message_length() {
    let info: RelayInformation =
        serde_json::from_str(r#"{"name":"relay","limitation":{"max_message_length":1048576}}"#)
            .unwrap();

    assert_eq!(info.limitation.max_message_length, Some(1_048_576));
}

#[test]
fn missing_nip11_message_limit_allows_publish_size() {
    assert!(validate_event_size_against_limit(10_000, None).is_ok());
}

#[test]
fn oversized_event_is_rejected_locally() {
    let error = validate_event_size_against_limit(101, Some(100)).unwrap_err();

    assert!(matches!(
        error,
        RelayClientError::EventTooLarge {
            actual: 101,
            max: 100
        }
    ));
}

#[test]
fn history_page_filters_clamp_limit_and_include_until() {
    let channel_filter = TuiRelayClient::channel_history_page_filter("channel-1", 5000, Some(42));
    assert_eq!(channel_filter["limit"], json!(2000));
    assert_eq!(channel_filter["until"], json!(42));
    let kinds = channel_filter["kinds"].as_array().unwrap();
    assert!(kinds.contains(&json!(buzz_core::kind::KIND_FORUM_POST)));
    assert!(kinds.contains(&json!(buzz_core::kind::KIND_FORUM_COMMENT)));
    assert!(!kinds.contains(&json!(KIND_STREAM_MESSAGE_EDIT)));
    assert_eq!(
        TuiRelayClient::thread_page_filter("channel-1", "event-1", 0, Some(7))["limit"],
        json!(500)
    );
}

#[test]
fn relay_agents_filter_queries_agent_profile_and_nip_ap_managed_agents() {
    assert_eq!(
        TuiRelayClient::relay_agents_filter(900),
        json!({
            "kinds": [KIND_AGENT_PROFILE, KIND_MANAGED_AGENT],
            "limit": 500,
        })
    );
}

#[test]
fn parse_relay_agent_event_overwrites_forged_pubkey_with_author() {
    let event = agent_profile_event(r#"{"pubkey":"forged","name":"agent-1"}"#);
    let agent = parse_relay_agent_event(&event).unwrap();

    assert_eq!(agent.pubkey, event.pubkey.to_hex());
    assert_eq!(agent.name, "agent-1");
}

#[test]
fn parse_relay_agent_event_defaults_sparse_invalid_content() {
    let event = agent_profile_event("not-json");
    let agent = parse_relay_agent_event(&event).unwrap();

    assert_eq!(agent.pubkey, event.pubkey.to_hex());
    assert_eq!(agent.name, event.pubkey.to_hex()[..8]);
    assert_eq!(agent.agent_type, "agent");
    assert_eq!(agent.status, "offline");
    assert!(agent.channels.is_empty());
    assert!(agent.channel_ids.is_empty());
    assert!(agent.capabilities.is_empty());
}

#[test]
fn relay_agent_presence_uses_snapshot_subject_and_defaults_missing_to_offline() {
    let mut agents = vec![
        RelayAgentInfo {
            pubkey: "agent-online".to_string(),
            status: "offline".to_string(),
            ..RelayAgentInfo::default()
        },
        RelayAgentInfo {
            pubkey: "agent-missing".to_string(),
            status: "online".to_string(),
            ..RelayAgentInfo::default()
        },
    ];
    let events = json!([
        {
            "pubkey": "relay-signing-key",
            "content": "online",
            "created_at": 42,
            "tags": [["p", "agent-online"]],
        },
    ]);

    apply_presence_to_relay_agents(&mut agents, &events);

    assert_eq!(agents[0].status, "online");
    assert_eq!(agents[1].status, "offline");
}

#[test]
fn relay_agent_presence_keeps_latest_valid_snapshot() {
    let mut agents = vec![RelayAgentInfo {
        pubkey: "agent".to_string(),
        status: "offline".to_string(),
        ..RelayAgentInfo::default()
    }];
    let events = json!([
        {
            "pubkey": "agent",
            "content": "online",
            "created_at": 10,
            "tags": [],
        },
        {
            "pubkey": "agent",
            "content": "away",
            "created_at": 20,
            "tags": [],
        },
        {
            "pubkey": "agent",
            "content": "busy",
            "created_at": 30,
            "tags": [],
        },
    ]);

    apply_presence_to_relay_agents(&mut agents, &events);

    assert_eq!(agents[0].status, "away");
}

#[test]
fn beekeeper_health_overlays_relay_agent_without_granting_controls() {
    let agent_pubkey = "a".repeat(64);
    let keys = Keys::generate();
    let mut agents = vec![RelayAgentInfo {
        pubkey: agent_pubkey.clone(),
        managed_by: Some("beekeeper".to_string()),
        management_mode: Some("external".to_string()),
        manager_pubkey: Some(keys.public_key().to_hex()),
        owner_pubkey: Some(keys.public_key().to_hex()),
        status: "online".to_string(),
        ..RelayAgentInfo::default()
    }];
    let event = EventBuilder::new(Kind::Custom(KIND_STREAM_MESSAGE as u16), "crash loop")
        .tags([
            Tag::parse(["t", "beekeeper-health"]).unwrap(),
            Tag::parse(["managed_by", "beekeeper"]).unwrap(),
            Tag::parse(["agent_pubkey", agent_pubkey.as_str()]).unwrap(),
            Tag::parse(["status", "restarting"]).unwrap(),
            Tag::parse(["restarts", "4"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(42))
        .sign_with_keys(&keys)
        .unwrap();
    let forged = EventBuilder::new(Kind::Custom(KIND_STREAM_MESSAGE as u16), "all good")
        .tags([
            Tag::parse(["t", "beekeeper-health"]).unwrap(),
            Tag::parse(["managed_by", "beekeeper"]).unwrap(),
            Tag::parse(["agent_pubkey", agent_pubkey.as_str()]).unwrap(),
            Tag::parse(["status", "healthy"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(43))
        .sign_with_keys(&Keys::generate())
        .unwrap();

    apply_beekeeper_health_to_relay_agents(&mut agents, &json!([event, forged]));

    assert_eq!(agents[0].health_status.as_deref(), Some("restarting"));
    assert_eq!(agents[0].health_detail.as_deref(), Some("crash loop"));
    assert_eq!(agents[0].health_restarts, Some(4));
    assert_eq!(agents[0].health_updated_at, Some(42));
    assert_eq!(agents[0].management_mode.as_deref(), Some("external"));
}

#[test]
fn relay_agent_parser_preserves_external_management_metadata() {
    let event = agent_profile_event(
        r#"{"name":"Reviewer","agent_type":"codex-acp","managed_by":"beekeeper","management_mode":"external","manager_pubkey":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
    );
    let agent = parse_relay_agent_event(&event).unwrap();

    assert_eq!(agent.agent_type, "codex-acp");
    assert_eq!(agent.managed_by.as_deref(), Some("beekeeper"));
    assert_eq!(agent.management_mode.as_deref(), Some("external"));
    assert_eq!(
        agent.manager_pubkey.as_deref(),
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    );
}

#[test]
fn relay_agent_parser_verifies_embedded_owner_attestation() {
    let owner = Keys::generate();
    let agent_keys = Keys::generate();
    let encoded = buzz_sdk::nip_oa::compute_auth_tag(&owner, &agent_keys.public_key(), "").unwrap();
    let auth_tag: Tag = serde_json::from_str(&encoded).unwrap();
    let event = EventBuilder::new(
        Kind::Custom(KIND_AGENT_PROFILE as u16),
        r#"{"name":"Reviewer","managed_by":"beekeeper","management_mode":"external"}"#,
    )
    .tags([auth_tag])
    .sign_with_keys(&agent_keys)
    .unwrap();

    let agent = parse_relay_agent_event(&event).unwrap();

    assert_eq!(
        agent.owner_pubkey.as_deref(),
        Some(owner.public_key().to_hex().as_str())
    );
}

#[test]
fn parse_relay_agent_event_preserves_public_respond_to_mode() {
    let event =
        agent_profile_event(r#"{"name":"Scout","respond_to":"nobody","respond_to_allowlist":[]}"#);
    let agent = parse_relay_agent_event(&event).unwrap();

    assert_eq!(agent.respond_to.as_deref(), Some("nobody"));
    assert!(agent.respond_to_allowlist.is_empty());
}

#[test]
fn parse_relay_agent_event_accepts_nip_ap_managed_agent_projection() {
    let d_tag = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let event = managed_agent_event(
        d_tag,
        r#"{"name":"Scout","respond_to":"allowlist","respond_to_allowlist":["bbbb"]}"#,
    );
    let agent = parse_relay_agent_event(&event).unwrap();
    let owner_pubkey = event.pubkey.to_hex();

    assert_eq!(agent.pubkey, d_tag);
    assert_eq!(agent.owner_pubkey.as_deref(), Some(owner_pubkey.as_str()));
    assert_eq!(agent.name, "Scout");
    assert_eq!(agent.agent_type, "managed-agent");
    assert_eq!(agent.respond_to.as_deref(), Some("allowlist"));
    assert_eq!(agent.respond_to_allowlist, vec!["bbbb"]);
}

#[test]
fn parse_relay_agent_event_rejects_malformed_nip_ap_projection_without_d_tag() {
    let event = client()
        .sign_event(EventBuilder::new(
            Kind::Custom(KIND_MANAGED_AGENT as u16),
            r#"{"name":"Scout"}"#,
        ))
        .unwrap();

    assert!(parse_relay_agent_event(&event).is_none());
}

#[test]
fn parse_not_before_accepts_ascii_seconds_only() {
    assert_eq!(parse_not_before("0"), Some(0));
    assert_eq!(parse_not_before("42"), Some(42));
    assert_eq!(parse_not_before(""), None);
    assert_eq!(parse_not_before("042"), None);
    assert_eq!(parse_not_before("42s"), None);
}

#[test]
fn parse_reminder_content_accepts_target_and_note_only_reminders() {
    let target = r#"{"status":"pending","target":{"eventId":"e","channelId":"c","preview":"p","authorPubkey":"a"}}"#;
    assert_eq!(
        parse_reminder_content(target)
            .and_then(|content| content.target)
            .map(|target| target.event_id),
        Some("e".to_string())
    );

    let note = r#"{"status":"pending","note":"standalone"}"#;
    assert_eq!(
        parse_reminder_content(note).and_then(|content| content.note),
        Some("standalone".to_string())
    );
}

#[test]
fn parse_reminder_content_rejects_malformed_plaintext() {
    assert!(parse_reminder_content("not json").is_none());
    assert!(parse_reminder_content(r#"{"status":"waiting","note":"x"}"#).is_none());
    assert!(parse_reminder_content(r#"{"status":"pending"}"#).is_none());
    assert!(parse_reminder_content(r#"{"status":"pending","note":1}"#).is_none());
}

#[test]
fn group_reminders_buckets_pending_and_hides_terminal_states() {
    let now = 86_400 * 10 + 12 * 60 * 60;
    let groups = group_reminders(
        &[
            reminder("over", Some(now - 1), ReminderStatus::Pending),
            reminder("today", Some(now + 60), ReminderStatus::Pending),
            reminder("upcoming", Some(now + 86_400), ReminderStatus::Pending),
            reminder("done", Some(now - 1), ReminderStatus::Done),
            reminder("cancelled", Some(now - 1), ReminderStatus::Cancelled),
            reminder("missing", None, ReminderStatus::Pending),
        ],
        now,
    );
    assert_eq!(
        groups
            .iter()
            .map(|group| (
                group.label,
                group
                    .reminders
                    .iter()
                    .map(|reminder| reminder.id.as_str())
                    .collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("Overdue", vec!["over"]),
            ("Today", vec!["today"]),
            ("Upcoming", vec!["upcoming"]),
        ]
    );
    assert_eq!(
        count_due_reminders(
            &[
                reminder("over", Some(now - 1), ReminderStatus::Pending),
                reminder("future", Some(now + 1), ReminderStatus::Pending),
            ],
            now,
        ),
        1
    );
}

#[test]
fn reminder_event_construction_uses_kind_tags_and_encrypted_content() {
    let client = client();
    let event = client
        .build_reminder_event(
            "reminder-id",
            reminder_content(),
            Some(123),
            None,
            Some(100),
        )
        .expect("build reminder");

    assert_eq!(event.kind.as_u16(), KIND_EVENT_REMINDER as u16);
    assert_eq!(
        find_tag_value(event.tags.iter(), "d").as_deref(),
        Some("reminder-id")
    );
    assert_eq!(
        find_tag_value(event.tags.iter(), "not_before").as_deref(),
        Some("123")
    );
    assert!(find_tag_value(event.tags.iter(), "expiration").is_none());
    let plaintext = nip44::decrypt(
        client.keys.secret_key(),
        &client.keys.public_key(),
        event.content.as_str(),
    )
    .expect("decrypt reminder");
    assert_eq!(
        parse_reminder_content(&plaintext).map(|content| content.status),
        Some(ReminderStatus::Pending)
    );
}

#[test]
fn terminal_reminder_event_omits_not_before_and_adds_expiration() {
    let client = client();
    let mut content = reminder_content();
    content.status = ReminderStatus::Done;
    let event = client
        .build_reminder_event("same-d", content, None, Some(999), Some(501))
        .expect("build terminal reminder");

    assert_eq!(event.created_at.as_secs(), 501);
    assert_eq!(
        find_tag_value(event.tags.iter(), "d").as_deref(),
        Some("same-d")
    );
    assert!(find_tag_value(event.tags.iter(), "not_before").is_none());
    assert_eq!(
        find_tag_value(event.tags.iter(), "expiration").as_deref(),
        Some("999")
    );
}

#[test]
fn snooze_reminder_event_reuses_d_and_updates_not_before() {
    let client = client();
    let event = client
        .build_reminder_event(
            "stable-d",
            reminder_content(),
            Some(777),
            None,
            Some(monotonic_reminder_created_at(500)),
        )
        .expect("build snooze reminder");

    assert!(event.created_at.as_secs() > 500);
    assert_eq!(
        find_tag_value(event.tags.iter(), "d").as_deref(),
        Some("stable-d")
    );
    assert_eq!(
        find_tag_value(event.tags.iter(), "not_before").as_deref(),
        Some("777")
    );
    assert!(find_tag_value(event.tags.iter(), "expiration").is_none());
}

#[test]
fn relay_http_to_ws_url_accepts_http_inputs() {
    assert_eq!(
        relay_http_to_ws_url("https://relay.example/"),
        "wss://relay.example"
    );
    assert_eq!(
        relay_http_to_ws_url("http://localhost:3000"),
        "ws://127.0.0.1:3000"
    );
}

#[test]
fn delivery_reconciliation_never_retries_moderation_side_effects() {
    let keys = Keys::generate();
    let ordinary = EventBuilder::new(Kind::TextNote, "hello")
        .sign_with_keys(&keys)
        .unwrap();
    let moderation = EventBuilder::new(Kind::Custom(KIND_REPORT as u16), "")
        .sign_with_keys(&keys)
        .unwrap();
    let admin = EventBuilder::new(Kind::Custom(RELAY_ADMIN_REMOVE_MEMBER as u16), "")
        .sign_with_keys(&keys)
        .unwrap();

    assert!(delivery_reconciliation_safe(&ordinary));
    assert!(!delivery_reconciliation_safe(&moderation));
    assert!(!delivery_reconciliation_safe(&admin));
}

#[test]
fn channel_message_filter_scopes_to_channel_and_message_kinds() {
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let filter = TuiRelayClient::channel_messages_filter(channel_id, Some(42));
    let value = serde_json::to_value(filter).unwrap();

    assert_eq!(
        value.get("#h").and_then(Value::as_array).cloned(),
        Some(vec![json!(channel_id.to_string())])
    );
    assert_eq!(value.get("since").and_then(Value::as_u64), Some(42));
    assert_eq!(
        value.get("kinds").and_then(Value::as_array).cloned(),
        Some(vec![
            json!(buzz_core::kind::KIND_DELETION),
            json!(KIND_REACTION),
            json!(KIND_STREAM_MESSAGE),
            json!(buzz_core::kind::KIND_NIP29_DELETE_EVENT),
            json!(KIND_STREAM_MESSAGE_V2),
            json!(KIND_STREAM_MESSAGE_EDIT),
            json!(buzz_core::kind::KIND_STREAM_MESSAGE_DIFF),
            json!(buzz_core::kind::KIND_SYSTEM_MESSAGE),
            json!(43001),
            json!(43002),
            json!(43003),
            json!(43004),
            json!(43005),
            json!(43006),
            json!(buzz_core::kind::KIND_FORUM_POST),
            json!(buzz_core::kind::KIND_FORUM_COMMENT),
            json!(KIND_HUDDLE_STARTED),
        ])
    );
}

#[test]
fn unread_filter_starts_after_read_frontier_and_counts_timeline_rows() {
    let filter = TuiRelayClient::channel_unread_filter("9ba26a41-91b9-4c57-83a9-08afd46330d2", 42);

    assert_eq!(
        filter["#h"],
        json!(["9ba26a41-91b9-4c57-83a9-08afd46330d2"])
    );
    assert_eq!(filter["since"], 43);
    assert_eq!(filter["limit"], 100);
    assert_eq!(
        filter["kinds"],
        json!([
            KIND_STREAM_MESSAGE,
            KIND_STREAM_MESSAGE_V2,
            buzz_core::kind::KIND_STREAM_MESSAGE_DIFF,
            buzz_core::kind::KIND_FORUM_POST,
            buzz_core::kind::KIND_FORUM_COMMENT,
        ])
    );
}

#[test]
fn unread_message_respects_message_and_thread_read_frontiers() {
    let root_id = "11".repeat(32);
    let reply_id = "22".repeat(32);
    let reply = TuiMessageView {
        id: reply_id.clone(),
        created_at: 50,
        channel_id: WINDOW_CHANNEL.to_string(),
        thread_root_id: Some(root_id.clone()),
        ..TuiMessageView::default()
    };

    assert!(message_is_unread(
        &reply,
        42,
        &BTreeMap::new(),
        "current-user"
    ));

    let mut frontiers = BTreeMap::new();
    frontiers.insert(thread_context_key(&root_id), 50);
    assert!(!message_is_unread(&reply, 42, &frontiers, "current-user"));

    frontiers.clear();
    frontiers.insert(msg_context_key(&reply_id), 50);
    assert!(!message_is_unread(&reply, 42, &frontiers, "current-user"));

    let huddle = TuiMessageView {
        kind: u64::from(KIND_HUDDLE_STARTED),
        created_at: 51,
        ..TuiMessageView::default()
    };
    assert!(!message_is_unread(
        &huddle,
        42,
        &BTreeMap::new(),
        "current-user"
    ));
}

#[test]
fn unread_message_ignores_current_users_events() {
    let message = TuiMessageView {
        pubkey: "CURRENT-USER".to_string(),
        created_at: 50,
        ..TuiMessageView::default()
    };

    assert!(!message_is_unread(
        &message,
        42,
        &BTreeMap::new(),
        "current-user"
    ));
}

#[test]
fn build_message_event_uses_sdk_builder_and_tui_signer() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let event = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Stream,
            "hello from tui",
            &[],
            None,
            &[],
        )
        .unwrap();

    assert_eq!(event.kind, Kind::Custom(KIND_STREAM_MESSAGE as u16));
    assert_eq!(event.content, "hello from tui");
    assert_eq!(event.pubkey, client.keys.public_key());
    assert!(event.tags.iter().any(
        |tag| tag.as_slice().first().map(String::as_str) == Some("h")
            && tag.as_slice().get(1) == Some(&channel_id.to_string())
    ));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice().first().map(String::as_str) == Some("auth")));
}

#[test]
fn build_message_event_tags_nip27_pubkey_mentions() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let event = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Stream,
            "hello nostr:npub10elfcs4fr0l0r8af98jlmgdh9c8tcxjvz9qkw038js35mp4dma8qzvjptg",
            &[],
            None,
            &[],
        )
        .unwrap();

    assert!(event.tags.iter().any(|tag| {
        let parts = tag.as_slice();
        parts.first().map(String::as_str) == Some("p") && parts.get(1) == Some(&pubkey.into())
    }));
}

#[test]
fn build_message_event_tags_sidecar_mentions_without_changing_content() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let pubkey = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
    let event = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Stream,
            "hello @Helper",
            &[pubkey.to_string()],
            None,
            &[],
        )
        .unwrap();

    assert_eq!(event.content, "hello @Helper");
    assert!(event.tags.iter().any(|tag| {
        let parts = tag.as_slice();
        parts.first().map(String::as_str) == Some("p") && parts.get(1) == Some(&pubkey.into())
    }));
}

#[test]
fn build_message_event_ignores_nip27_mentions_inside_code() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let event = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Stream,
            "`nostr:npub10elfcs4fr0l0r8af98jlmgdh9c8tcxjvz9qkw038js35mp4dma8qzvjptg`",
            &[],
            None,
            &[],
        )
        .unwrap();

    assert!(!event
        .tags
        .iter()
        .any(|tag| tag.as_slice().first().map(String::as_str) == Some("p")));
}

#[test]
fn normalize_message_event_projects_raw_event_to_tui_view() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let event = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Stream,
            "normalized",
            &[],
            None,
            &[],
        )
        .unwrap();

    let message = TuiRelayClient::normalize_message_event(&event);

    assert_eq!(message.id, event.id.to_hex());
    assert_eq!(message.pubkey, event.pubkey.to_hex());
    assert_eq!(message.kind, KIND_STREAM_MESSAGE as u64);
    assert_eq!(message.content, "normalized");
    assert_eq!(message.created_at, event.created_at.as_secs());
    assert_eq!(message.channel_id, channel_id.to_string());
    assert_eq!(message.thread_root_id, None);
}

#[test]
fn build_message_event_uses_forum_kinds_for_posts_and_comments() {
    let client = client();
    let channel_id = Uuid::parse_str("9ba26a41-91b9-4c57-83a9-08afd46330d2").unwrap();
    let post = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Forum,
            "forum post",
            &[],
            None,
            &[],
        )
        .unwrap();
    let comment = client
        .build_message_event(
            channel_id,
            ChannelMessageSurface::Forum,
            "forum comment",
            &[],
            Some((post.id, post.id)),
            &[],
        )
        .unwrap();

    assert_eq!(
        post.kind,
        Kind::Custom(buzz_core::kind::KIND_FORUM_POST as u16)
    );
    assert_eq!(
        comment.kind,
        Kind::Custom(buzz_core::kind::KIND_FORUM_COMMENT as u16)
    );
    assert!(comment.tags.iter().any(|tag| {
        let parts = tag.as_slice();
        parts.first().map(String::as_str) == Some("e")
            && parts.get(1) == Some(&post.id.to_hex())
            && parts.get(3).map(String::as_str) == Some("reply")
    }));
}

#[test]
fn normalize_message_value_projects_thread_root() {
    let value = json!({
        "id": "reply",
        "pubkey": "author",
        "kind": KIND_STREAM_MESSAGE,
        "content": "reply",
        "created_at": 42,
        "tags": [
            ["h", "9ba26a41-91b9-4c57-83a9-08afd46330d2"],
            ["e", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "", "root"],
            ["e", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "", "reply"]
        ]
    });

    let message = TuiRelayClient::normalize_message_value(&value).expect("message");

    assert_eq!(message.channel_id, "9ba26a41-91b9-4c57-83a9-08afd46330d2");
    assert_eq!(
        message.thread_root_id.as_deref(),
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    );
}

#[test]
fn build_read_state_event_encrypts_niprs_payload() {
    let client = client();
    let client_id = "11111111111111111111111111111111";
    let slot_id = "22222222222222222222222222222222";
    let event = client
        .build_read_state_event(
            client_id,
            slot_id,
            BTreeMap::from([("channel-1".to_string(), 42)]),
            Some(100),
        )
        .unwrap();

    assert_eq!(event.kind, Kind::Custom(KIND_READ_STATE as u16));
    assert_eq!(event.created_at.as_secs(), 100);
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["d".to_string(), format!("read-state:{slot_id}")]));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["t", "read-state"]));

    let plaintext = nip44::decrypt(
        client.keys.secret_key(),
        &client.keys.public_key(),
        &event.content,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&plaintext).unwrap(),
        json!({
            "v": 1,
            "client_id": client_id,
            "contexts": {
                "channel-1": 42
            }
        })
    );
}

#[test]
fn read_state_slots_merge_by_max_frontier() {
    let mut merged = BTreeMap::from([("channel-a".to_string(), 10), ("channel-b".to_string(), 30)]);
    merge_read_state_contexts(
        &mut merged,
        BTreeMap::from([
            ("channel-a".to_string(), 20),
            ("channel-b".to_string(), 15),
            ("channel-c".to_string(), 40),
        ]),
    );
    assert_eq!(merged["channel-a"], 20);
    assert_eq!(merged["channel-b"], 30);
    assert_eq!(merged["channel-c"], 40);
}

#[test]
fn channel_preferences_are_encrypted_and_preserve_all_entries() {
    let client = client();
    let entries = BTreeMap::from([
        (
            "channel-a".to_string(),
            ChannelPreferenceEntry {
                enabled: true,
                updated_at: 10,
            },
        ),
        (
            "channel-b".to_string(),
            ChannelPreferenceEntry {
                enabled: false,
                updated_at: 20,
            },
        ),
    ]);
    let event = client
        .build_channel_preference_event(ChannelPreferenceStoreKind::Stars, entries, Some(100))
        .unwrap();
    assert!(serde_json::from_str::<Value>(&event.content).is_err());
    let plaintext = nip44::decrypt(
        client.keys.secret_key(),
        &client.keys.public_key(),
        &event.content,
    )
    .unwrap();
    let payload: Value = serde_json::from_str(&plaintext).unwrap();
    assert_eq!(payload["channels"]["channel-a"]["starred"], true);
    assert_eq!(payload["channels"]["channel-b"]["starred"], false);
}

#[test]
fn channel_sections_are_encrypted_to_self() {
    let client = client();
    let store = ChannelSectionStore {
        version: 1,
        sections: vec![ChannelSectionRecord {
            id: "section-a".to_string(),
            name: "Important".to_string(),
            order: 0,
        }],
        assignments: BTreeMap::from([("channel-a".to_string(), "section-a".to_string())]),
    };
    let event = client.build_channel_section_event(&store, 100).unwrap();
    let plaintext = nip44::decrypt(
        client.keys.secret_key(),
        &client.keys.public_key(),
        &event.content,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<ChannelSectionStore>(&plaintext).unwrap(),
        store
    );
}

#[test]
fn structural_aux_applies_latest_authorized_edit_and_deletion() {
    let mut messages = vec![
        TuiMessageView {
            id: "keep".to_string(),
            pubkey: "alice".to_string(),
            content: "original".to_string(),
            ..TuiMessageView::default()
        },
        TuiMessageView {
            id: "remove".to_string(),
            pubkey: "bob".to_string(),
            ..TuiMessageView::default()
        },
    ];
    let events = vec![
        json!({"id":"edit-old","pubkey":"alice","kind":KIND_STREAM_MESSAGE_EDIT,"content":"old","created_at":10,"tags":[["e","keep"]]}),
        json!({"id":"edit-new","pubkey":"alice","kind":KIND_STREAM_MESSAGE_EDIT,"content":"new","created_at":20,"tags":[["e","keep"]]}),
        json!({"id":"forged","pubkey":"mallory","kind":KIND_STREAM_MESSAGE_EDIT,"content":"forged","created_at":30,"tags":[["e","keep"]]}),
        json!({"id":"delete","pubkey":"bob","kind":buzz_core::kind::KIND_DELETION,"created_at":40,"tags":[["e","remove"]]}),
    ];
    apply_structural_aux_events(&mut messages, &events);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content, "new");
    assert_eq!(messages[0].edit_event_id.as_deref(), Some("edit-new"));
}

#[test]
fn dm_metadata_is_classified_as_direct_message() {
    let channel = parse_channel_metadata_event(&json!({
        "pubkey": "owner",
        "created_at": 10,
        "tags": [
            ["d", WINDOW_CHANNEL],
            ["name", "DM"],
            ["t", "dm"],
            ["private"],
            ["p", "alice"],
            ["p", "bob"]
        ]
    }))
    .unwrap();
    assert_eq!(channel.kind, ConversationKind::DirectMessage);
    assert_eq!(channel.channel_type, "dm");
    assert_eq!(channel.participant_pubkeys, vec!["alice", "bob"]);
}

#[test]
fn profile_field_update_preserves_legacy_name() {
    let client = client();
    let current = json!({"display_name": "Alice", "name": "alice-legacy", "about": "old", "custom": {"preserve": true}});
    let event = client
        .build_profile_field_event(&current, ProfileField::About, "new")
        .unwrap();
    let content: Value = serde_json::from_str(&event.content).unwrap();
    assert_eq!(content["name"], "alice-legacy");
    assert_eq!(content["about"], "new");
    assert_eq!(content["custom"], json!({"preserve": true}));
}

#[test]
fn user_status_event_uses_general_d_tag_and_optional_emoji() {
    let event = client()
        .build_user_status_event("  heads down  ", "  🚧  ")
        .unwrap();

    assert_eq!(event.kind, Kind::Custom(KIND_USER_STATUS as u16));
    assert_eq!(event.content, "heads down");
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["d", "general"]));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["emoji", "🚧"]));

    let cleared = client().build_user_status_event("", "").unwrap();
    assert_eq!(cleared.content, "");
    assert!(!cleared
        .tags
        .iter()
        .any(|tag| tag.as_slice().first().map(String::as_str) == Some("emoji")));
}

#[test]
fn pull_request_review_event_targets_current_commit() {
    let owner = "a".repeat(64);
    let author = "b".repeat(64);
    let pull_request = GitPullRequest {
        id: "c".repeat(64),
        repo_owner: owner.clone(),
        repo_id: "buzz".to_string(),
        author: author.clone(),
        commit: "d".repeat(40),
        ..GitPullRequest::default()
    };

    let event = client()
        .build_pull_request_review_event(&pull_request, true)
        .unwrap();

    assert_eq!(event.kind, Kind::TextNote);
    assert_eq!(event.content, "Approved these changes");
    assert!(event
        .tags
        .iter()
        .any(|tag| { tag.as_slice() == ["e", pull_request.id.as_str(), "", "root"] }));
    assert!(event
        .tags
        .iter()
        .any(|tag| { tag.as_slice() == ["a", repo_coordinate(&owner, "buzz").as_str()] }));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["p", owner.as_str()]));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["p", author.as_str()]));
    assert!(event
        .tags
        .iter()
        .any(|tag| tag.as_slice() == ["t", "approval"]));
    assert!(event
        .tags
        .iter()
        .any(|tag| { tag.as_slice() == ["c", pull_request.commit.as_str()] }));
}

#[tokio::test]
async fn tui_refuses_to_publish_merged_status_without_a_git_merge() {
    let error = client()
        .set_pull_request_status(&GitPullRequest::default(), GitStatus::AppliedOrResolved)
        .await
        .unwrap_err();

    assert!(
        matches!(error, RelayClientError::Builder(message) if message.contains("actual git merge"))
    );
}

#[test]
fn pull_request_parser_trusts_lifecycle_and_current_commit_reviews() {
    let owner = "a".repeat(64);
    let author = "b".repeat(64);
    let reviewer = "c".repeat(64);
    let requested = "d".repeat(64);
    let outsider = "e".repeat(64);
    let root_id = "f".repeat(64);
    let root = json!({
        "id": root_id,
        "kind": KIND_GIT_PULL_REQUEST,
        "pubkey": author,
        "content": "Body",
        "created_at": 10,
        "tags": [
            ["a", repo_coordinate(&owner, "buzz")],
            ["p", reviewer],
            ["subject", "Safer PR parsing"],
            ["c", "old-commit"],
            ["clone", "https://example.test/buzz.git"],
            ["branch-name", "feature"]
        ]
    });
    let events = vec![
        root.clone(),
        json!({"id":"update-trusted","kind":KIND_GIT_PR_UPDATE,"pubkey":author,"created_at":20,"tags":[["E",root_id],["c","new-commit"],["clone","https://example.test/new.git"]]}),
        json!({"id":"update-forged","kind":KIND_GIT_PR_UPDATE,"pubkey":outsider,"created_at":99,"tags":[["E",root_id],["c","evil-commit"]]}),
        json!({"id":"request","kind":KIND_TEXT_NOTE,"pubkey":owner,"created_at":21,"tags":[["e",root_id],["p",requested],["t","review-request"]]}),
        json!({"id":"stale","kind":KIND_TEXT_NOTE,"pubkey":reviewer,"created_at":22,"tags":[["e",root_id],["t","approval"],["c","old-commit"]]}),
        json!({"id":"changes","kind":KIND_TEXT_NOTE,"pubkey":reviewer,"created_at":23,"tags":[["e",root_id],["t","changes-requested"],["c","new-commit"]]}),
        json!({"id":"approval","kind":KIND_TEXT_NOTE,"pubkey":reviewer,"created_at":24,"tags":[["e",root_id],["t","approval"],["c","new-commit"]]}),
        json!({"id":"requested-approval","kind":KIND_TEXT_NOTE,"pubkey":requested,"created_at":25,"tags":[["e",root_id],["t","approval"],["c","new-commit"]]}),
        json!({"id":"forged-review","kind":KIND_TEXT_NOTE,"pubkey":outsider,"created_at":100,"tags":[["e",root_id],["t","changes-requested"],["c","new-commit"]]}),
        json!({"id":"forged-status","kind":KIND_GIT_STATUS_MERGED,"pubkey":outsider,"created_at":100,"tags":[["e",root_id]]}),
        json!({"id":"closed","kind":KIND_GIT_STATUS_CLOSED,"pubkey":owner,"created_at":30,"tags":[["e",root_id]]}),
    ];

    let pull_request = parse_pull_request(&root, &events, &owner, "buzz");

    assert_eq!(pull_request.title, "Safer PR parsing");
    assert_eq!(pull_request.commit, "new-commit");
    assert_eq!(pull_request.clone_urls, ["https://example.test/new.git"]);
    assert_eq!(pull_request.status, "closed");
    assert_eq!(pull_request.status_created_at, Some(30));
    assert_eq!(pull_request.approval_count, 2);
    assert_eq!(pull_request.change_request_count, 0);
    assert_eq!(pull_request.review_created_at, Some(25));
    assert_eq!(pull_request.updated_at, 30);
}

#[test]
fn workflow_secret_is_extracted_only_from_structured_response_message() {
    assert_eq!(
        workflow_webhook_secret(&json!({
            "message": "response:{\"webhook_secret\":\"one-time-secret\"}"
        })),
        Some("one-time-secret".to_string())
    );
    assert_eq!(
        workflow_webhook_secret(&json!({"message": "accepted"})),
        None
    );
    assert_eq!(
        workflow_webhook_secret(&json!({"message": "response:not-json"})),
        None
    );
}

#[tokio::test]
async fn profile_update_reads_remote_metadata_even_with_a_cold_local_cache() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let keys = Keys::generate();
    let remote = EventBuilder::new(
        Kind::Metadata,
        r#"{"name":"remote-name","about":"old","custom":{"keep":true}}"#,
    )
    .sign_with_keys(&keys)
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let (header_end, length) = loop {
                let mut chunk = [0; 4096];
                let len = socket.read(&mut chunk).await.unwrap();
                assert!(len > 0);
                request.extend_from_slice(&chunk[..len]);
                if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]);
                    let length = headers
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                        .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                        .unwrap_or(0);
                    break (end + 4, length);
                }
            };
            while request.len() < header_end + length {
                let mut chunk = [0; 4096];
                let len = socket.read(&mut chunk).await.unwrap();
                assert!(len > 0);
                request.extend_from_slice(&chunk[..len]);
            }
            let response = if request.starts_with(b"POST /query ") {
                serde_json::to_string(&vec![remote.clone()]).unwrap()
            } else if request.starts_with(b"POST /events ") {
                let event: Event =
                    serde_json::from_slice(&request[header_end..header_end + length]).unwrap();
                let response =
                    json!({"accepted": true, "event_id": event.id.to_hex(), "message": ""})
                        .to_string();
                tx.send(event).unwrap();
                response
            } else {
                "{}".into()
            };
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes()).await.unwrap();
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let local = std::sync::Arc::new(
        crate::local_relay::LocalRelayRuntime::open(temp.path(), &url, &keys.public_key().to_hex())
            .unwrap(),
    );
    let mut client = TuiRelayClient::new(&url, &keys.secret_key().to_secret_hex(), None).unwrap();
    local.set_upstream_client(client.shared.clone());
    client.local = Some(local);
    tokio::time::timeout(
        Duration::from_secs(5),
        client.set_profile_field(ProfileField::About, "new"),
    )
    .await
    .unwrap()
    .unwrap();
    let written = rx.recv().await.unwrap();
    let content: Value = serde_json::from_str(&written.content).unwrap();
    assert_eq!(
        content,
        json!({"name":"remote-name", "about":"new", "custom":{"keep":true}})
    );
    server.abort();
}
