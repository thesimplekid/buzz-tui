use std::collections::{BTreeMap, BTreeSet};

use buzz_app_core::client::{
    huddle_started_description, is_conversational_unread_kind, Channel, ConversationKind, Message,
    SystemMessage, UserProfile,
};
use chrono::{Local, TimeZone};
use nostr::{PublicKey, ToBech32};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MessageBlock {
    Paragraph(String),
    Quote(String),
    CodeBlock {
        language: Option<String>,
        code: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GroupedChannels {
    pub starred: Vec<Channel>,
    pub channels: Vec<Channel>,
    pub direct_messages: Vec<Channel>,
}

pub fn short_id(id: &str) -> String {
    if id.len() <= 12 {
        id.to_string()
    } else {
        format!("{}…", &id[..12])
    }
}

pub fn format_pubkey_label(pubkey: &str, profiles: &BTreeMap<String, UserProfile>) -> String {
    if let Some(profile) = profiles.get(pubkey) {
        if !profile.display_name.trim().is_empty() {
            return profile.display_name.trim().to_string();
        }
        if !profile.name.trim().is_empty() {
            return profile.name.trim().to_string();
        }
        if !profile.nip05.trim().is_empty() {
            return profile.nip05.trim().to_string();
        }
    }
    if let Ok(parsed) = PublicKey::from_hex(pubkey) {
        let Ok(npub) = parsed.to_bech32();
        return format!("{}…{}", &npub[..10], &npub[npub.len().saturating_sub(4)..]);
    }
    short_id(pubkey)
}

pub fn channel_display_name(
    channel: &Channel,
    own_pubkey: Option<&str>,
    profiles: &BTreeMap<String, UserProfile>,
) -> String {
    if channel.kind == ConversationKind::DirectMessage {
        let others: Vec<String> = channel
            .participant_pubkeys
            .iter()
            .filter(|pubkey| own_pubkey != Some(pubkey.as_str()))
            .map(|pubkey| format_pubkey_label(pubkey, profiles))
            .collect();
        if !others.is_empty() {
            return others.join(", ");
        }
    }
    if channel.name.trim().is_empty() {
        short_id(&channel.id)
    } else {
        channel.name.clone()
    }
}

pub fn group_channels(
    channels: &[Channel],
    starred_ids: &BTreeSet<String>,
    filter: &str,
    own_pubkey: Option<&str>,
    profiles: &BTreeMap<String, UserProfile>,
) -> GroupedChannels {
    let needle = filter.trim().to_ascii_lowercase();
    let mut grouped = GroupedChannels::default();
    let mut visible: Vec<Channel> = channels
        .iter()
        .filter(|channel| !channel.archived)
        .filter(|channel| {
            if needle.is_empty() {
                return true;
            }
            let display = channel_display_name(channel, own_pubkey, profiles).to_ascii_lowercase();
            display.contains(&needle)
                || channel.name.to_ascii_lowercase().contains(&needle)
                || channel.topic.to_ascii_lowercase().contains(&needle)
        })
        .cloned()
        .collect();

    visible.sort_by(|a, b| {
        channel_display_name(a, own_pubkey, profiles)
            .to_ascii_lowercase()
            .cmp(&channel_display_name(b, own_pubkey, profiles).to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    for channel in visible {
        if starred_ids.contains(&channel.id) {
            grouped.starred.push(channel);
        } else if channel.kind == ConversationKind::DirectMessage {
            grouped.direct_messages.push(channel);
        } else {
            grouped.channels.push(channel);
        }
    }

    grouped
}

pub fn format_timestamp(ts: u64) -> String {
    let Ok(secs) = i64::try_from(ts) else {
        return String::new();
    };
    Local
        .timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn format_date_header(ts: u64) -> String {
    let Ok(secs) = i64::try_from(ts) else {
        return String::new();
    };
    Local
        .timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.format("%A, %b %-d, %Y").to_string())
        .unwrap_or_default()
}

pub fn render_message_text(message: &Message, profiles: &BTreeMap<String, UserProfile>) -> String {
    if let Some(system) = SystemMessage::parse(message.kind, &message.content) {
        if let Some(described) = system.describe(|pubkey| format_pubkey_label(pubkey, profiles)) {
            return described;
        }
    }
    if let Some(huddle) = huddle_started_description(message.kind, &message.content) {
        return huddle.to_string();
    }
    message.content.clone()
}

pub fn is_system_row(message: &Message) -> bool {
    !is_conversational_unread_kind(message.kind)
}

pub fn parse_message_blocks(content: &str) -> Vec<MessageBlock> {
    let mut blocks = Vec::new();
    let mut paragraph_lines: Vec<String> = Vec::new();
    let mut quote_lines: Vec<String> = Vec::new();
    let mut in_code_fence = false;
    let mut code_lang: Option<String> = None;
    let mut code_lines: Vec<String> = Vec::new();

    let flush_paragraph = |lines: &mut Vec<String>, out: &mut Vec<MessageBlock>| {
        if !lines.is_empty() {
            out.push(MessageBlock::Paragraph(lines.join("\n")));
            lines.clear();
        }
    };
    let flush_quote = |lines: &mut Vec<String>, out: &mut Vec<MessageBlock>| {
        if !lines.is_empty() {
            out.push(MessageBlock::Quote(lines.join("\n")));
            lines.clear();
        }
    };

    for line in content.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code_fence {
                blocks.push(MessageBlock::CodeBlock {
                    language: code_lang.take(),
                    code: code_lines.join("\n"),
                });
                code_lines.clear();
                in_code_fence = false;
            } else {
                flush_paragraph(&mut paragraph_lines, &mut blocks);
                flush_quote(&mut quote_lines, &mut blocks);
                let lang = rest.trim();
                code_lang = (!lang.is_empty()).then(|| lang.to_string());
                in_code_fence = true;
            }
            continue;
        }

        if in_code_fence {
            code_lines.push(line.to_string());
            continue;
        }

        if let Some(quoted) = trimmed.strip_prefix("> ") {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            quote_lines.push(quoted.to_string());
            continue;
        }
        if trimmed == ">" {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            quote_lines.push(String::new());
            continue;
        }

        flush_quote(&mut quote_lines, &mut blocks);
        if line.trim().is_empty() {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
        } else {
            paragraph_lines.push(line.to_string());
        }
    }

    if in_code_fence {
        blocks.push(MessageBlock::CodeBlock {
            language: code_lang.take(),
            code: code_lines.join("\n"),
        });
    }
    flush_quote(&mut quote_lines, &mut blocks);
    flush_paragraph(&mut paragraph_lines, &mut blocks);

    if blocks.is_empty() && !content.is_empty() {
        blocks.push(MessageBlock::Paragraph(content.to_string()));
    }
    blocks
}

pub fn merge_messages_sorted(existing: &[Message], incoming: Vec<Message>) -> Vec<Message> {
    let mut by_id: BTreeMap<String, Message> = existing
        .iter()
        .cloned()
        .map(|message| (message.id.clone(), message))
        .collect();
    for message in incoming {
        by_id.insert(message.id.clone(), message);
    }
    let mut merged: Vec<Message> = by_id.into_values().collect();
    merged.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    merged
}

pub fn should_group_with_previous(previous: Option<&Message>, current: &Message) -> bool {
    let Some(prev) = previous else {
        return false;
    };
    if is_system_row(prev) || is_system_row(current) {
        return false;
    }
    prev.pubkey == current.pubkey
        && current.created_at.saturating_sub(prev.created_at) <= 300
        && format_date_header(prev.created_at) == format_date_header(current.created_at)
}

pub fn relay_host_label(relay_url: &str) -> String {
    let trimmed = relay_url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("wss://")
        .trim_start_matches("ws://")
        .trim_end_matches('/');
    if trimmed.is_empty() {
        "localhost".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_channel(id: &str, name: &str, kind: ConversationKind) -> Channel {
        Channel {
            id: id.to_string(),
            name: name.to_string(),
            kind,
            ..Channel::default()
        }
    }

    fn sample_message(id: &str, pubkey: &str, content: &str, created_at: u64) -> Message {
        Message {
            id: id.to_string(),
            pubkey: pubkey.to_string(),
            kind: 9,
            content: content.to_string(),
            created_at,
            channel_id: "chan-1".to_string(),
            ..Message::default()
        }
    }

    #[test]
    fn groups_starred_channels_and_dms_with_filtering() {
        let channels = vec![
            sample_channel("c1", "general", ConversationKind::Channel),
            sample_channel("c2", "alerts", ConversationKind::Channel),
            sample_channel("d1", "alice", ConversationKind::DirectMessage),
            Channel {
                archived: true,
                ..sample_channel("c3", "archived-room", ConversationKind::Channel)
            },
        ];
        let mut starred = BTreeSet::new();
        starred.insert("c2".to_string());
        let profiles = BTreeMap::new();

        let grouped = group_channels(&channels, &starred, "", None, &profiles);
        assert_eq!(grouped.starred.len(), 1);
        assert_eq!(grouped.starred[0].id, "c2");
        assert_eq!(grouped.channels.len(), 1);
        assert_eq!(grouped.channels[0].id, "c1");
        assert_eq!(grouped.direct_messages.len(), 1);
        assert_eq!(grouped.direct_messages[0].id, "d1");

        let filtered = group_channels(&channels, &starred, "gen", None, &profiles);
        assert!(filtered.starred.is_empty());
        assert_eq!(filtered.channels.len(), 1);
        assert_eq!(filtered.channels[0].id, "c1");
        assert!(filtered.direct_messages.is_empty());
    }

    #[test]
    fn parses_markdown_code_fences_quotes_and_paragraphs() {
        let input =
            "Hello team\n\n> quoted line\n> second quote\n\n```rust\nfn main() {}\n```\nDone";
        let blocks = parse_message_blocks(input);
        assert_eq!(
            blocks,
            vec![
                MessageBlock::Paragraph("Hello team".to_string()),
                MessageBlock::Quote("quoted line\nsecond quote".to_string()),
                MessageBlock::CodeBlock {
                    language: Some("rust".to_string()),
                    code: "fn main() {}".to_string(),
                },
                MessageBlock::Paragraph("Done".to_string()),
            ]
        );
    }

    #[test]
    fn merges_and_sorts_messages_deduplicating_by_id() {
        let existing = vec![
            sample_message("m2", "a", "second", 200),
            sample_message("m1", "a", "first", 100),
        ];
        let incoming = vec![
            sample_message("m2", "a", "second edited", 200),
            sample_message("m0", "b", "earlier", 50),
        ];
        let merged = merge_messages_sorted(&existing, incoming);
        let ids: Vec<&str> = merged.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["m0", "m1", "m2"]);
        assert_eq!(merged[2].content, "second edited");
    }

    #[test]
    fn groups_consecutive_messages_from_same_author_within_five_minutes() {
        let first = sample_message("m1", "alice", "hi", 1_700_000_000);
        let close = sample_message("m2", "alice", "there", 1_700_000_120);
        let far = sample_message("m3", "alice", "later", 1_700_000_900);
        let other = sample_message("m4", "bob", "hey", 1_700_000_130);

        assert!(should_group_with_previous(Some(&first), &close));
        assert!(!should_group_with_previous(Some(&first), &far));
        assert!(!should_group_with_previous(Some(&first), &other));
    }

    #[test]
    fn resolves_profile_labels_with_display_name_priority() {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "pk1".to_string(),
            UserProfile {
                pubkey: "pk1".to_string(),
                display_name: "Alice".to_string(),
                name: "alice_handle".to_string(),
                ..UserProfile::default()
            },
        );
        assert_eq!(format_pubkey_label("pk1", &profiles), "Alice");
    }
}
