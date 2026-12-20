use std::collections::{BTreeMap, BTreeSet};

use buzz_app_core::client::{
    huddle_started_description, is_conversational_unread_kind, Channel, ChannelSections,
    ConversationKind, Message, SystemMessage, UserProfile,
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
    DiffBlock(Vec<DiffLine>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiffLineKind {
    Added,
    Removed,
    Hunk,
    Context,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedChannelSection {
    pub id: String,
    pub name: String,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GroupedChannels {
    pub starred: Vec<Channel>,
    pub custom_sections: Vec<NamedChannelSection>,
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
    sections: &ChannelSections,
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

    let mut ordered_sections = sections.sections.clone();
    ordered_sections.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
    let mut section_buckets: BTreeMap<String, Vec<Channel>> = BTreeMap::new();

    for channel in visible {
        if starred_ids.contains(&channel.id) {
            grouped.starred.push(channel);
        } else if let Some(section_id) = sections.assignments.get(&channel.id) {
            if ordered_sections.iter().any(|s| &s.id == section_id) {
                section_buckets
                    .entry(section_id.clone())
                    .or_default()
                    .push(channel);
            } else if channel.kind == ConversationKind::DirectMessage {
                grouped.direct_messages.push(channel);
            } else {
                grouped.channels.push(channel);
            }
        } else if channel.kind == ConversationKind::DirectMessage {
            grouped.direct_messages.push(channel);
        } else {
            grouped.channels.push(channel);
        }
    }

    for section in ordered_sections {
        if let Some(items) = section_buckets.remove(&section.id) {
            if !items.is_empty() {
                grouped.custom_sections.push(NamedChannelSection {
                    id: section.id,
                    name: section.name,
                    channels: items,
                });
            }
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

pub fn is_diff_message(message: &Message) -> bool {
    message.kind == u64::from(buzz_core::kind::KIND_STREAM_MESSAGE_DIFF)
}

pub fn parse_diff_lines(raw: &str) -> Vec<DiffLine> {
    raw.lines()
        .map(|line| {
            let kind = if line.starts_with("@@") {
                DiffLineKind::Hunk
            } else if line.starts_with('+') && !line.starts_with("+++") {
                DiffLineKind::Added
            } else if line.starts_with('-') && !line.starts_with("---") {
                DiffLineKind::Removed
            } else {
                DiffLineKind::Context
            };
            DiffLine {
                kind,
                text: line.to_string(),
            }
        })
        .collect()
}

pub fn parse_message_blocks(content: &str, force_diff: bool) -> Vec<MessageBlock> {
    if force_diff {
        return vec![MessageBlock::DiffBlock(parse_diff_lines(content))];
    }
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
                let code = code_lines.join("\n");
                let lang = code_lang.take();
                if lang.as_deref().is_some_and(|l| {
                    l.eq_ignore_ascii_case("diff") || l.eq_ignore_ascii_case("patch")
                }) {
                    blocks.push(MessageBlock::DiffBlock(parse_diff_lines(&code)));
                } else {
                    blocks.push(MessageBlock::CodeBlock {
                        language: lang,
                        code,
                    });
                }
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

/// Extract trailing `@query` token at the end of a composer string if present.
pub fn active_mention_query(text: &str) -> Option<(usize, &str)> {
    let at_pos = text.rfind('@')?;
    if at_pos > 0 {
        let prev = text[..at_pos].chars().next_back()?;
        if !prev.is_whitespace() && prev != '(' && prev != '[' {
            return None;
        }
    }
    let query = &text[at_pos + 1..];
    if query.chars().any(char::is_whitespace) {
        return None;
    }
    Some((at_pos, query))
}

/// Replace the trailing `@query` with `@DisplayName `.
pub fn apply_mention_completion(text: &str, display_name: &str) -> String {
    let Some((at_pos, _)) = active_mention_query(text) else {
        return format!("{text}@{display_name} ");
    };
    format!("{}@{display_name} ", &text[..at_pos])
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
    use buzz_app_core::client::ChannelSection;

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
    fn groups_starred_custom_sections_channels_and_dms() {
        let channels = vec![
            sample_channel("c1", "general", ConversationKind::Channel),
            sample_channel("c2", "alerts", ConversationKind::Channel),
            sample_channel("c3", "platform", ConversationKind::Channel),
            sample_channel("d1", "alice", ConversationKind::DirectMessage),
            Channel {
                archived: true,
                ..sample_channel("c4", "archived-room", ConversationKind::Channel)
            },
        ];
        let mut starred = BTreeSet::new();
        starred.insert("c2".to_string());
        let mut sections = ChannelSections::default();
        sections.sections.push(ChannelSection {
            id: "sec-eng".to_string(),
            name: "Engineering".to_string(),
            order: 1,
        });
        sections
            .assignments
            .insert("c3".to_string(), "sec-eng".to_string());
        let profiles = BTreeMap::new();

        let grouped = group_channels(&channels, &starred, &sections, "", None, &profiles);
        assert_eq!(grouped.starred.len(), 1);
        assert_eq!(grouped.starred[0].id, "c2");
        assert_eq!(grouped.custom_sections.len(), 1);
        assert_eq!(grouped.custom_sections[0].name, "Engineering");
        assert_eq!(grouped.custom_sections[0].channels[0].id, "c3");
        assert_eq!(grouped.channels.len(), 1);
        assert_eq!(grouped.channels[0].id, "c1");
        assert_eq!(grouped.direct_messages.len(), 1);
        assert_eq!(grouped.direct_messages[0].id, "d1");

        let filtered = group_channels(&channels, &starred, &sections, "gen", None, &profiles);
        assert!(filtered.starred.is_empty());
        assert!(filtered.custom_sections.is_empty());
        assert_eq!(filtered.channels.len(), 1);
        assert_eq!(filtered.channels[0].id, "c1");
    }

    #[test]
    fn parses_markdown_code_fences_diffs_quotes_and_paragraphs() {
        let input = "Hello team\n\n> quoted line\n\n```diff\n@@ -1 +1 @@\n-old\n+new\n```\nDone";
        let blocks = parse_message_blocks(input, false);
        assert_eq!(
            blocks,
            vec![
                MessageBlock::Paragraph("Hello team".to_string()),
                MessageBlock::Quote("quoted line".to_string()),
                MessageBlock::DiffBlock(vec![
                    DiffLine {
                        kind: DiffLineKind::Hunk,
                        text: "@@ -1 +1 @@".to_string(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Removed,
                        text: "-old".to_string(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Added,
                        text: "+new".to_string(),
                    },
                ]),
                MessageBlock::Paragraph("Done".to_string()),
            ]
        );
    }

    #[test]
    fn extracts_and_applies_mention_completions() {
        assert_eq!(active_mention_query("hello @ali"), Some((6, "ali")));
        assert_eq!(active_mention_query("email@example.com"), None);
        assert_eq!(active_mention_query("hello @alice done"), None);
        assert_eq!(
            apply_mention_completion("hello @ali", "Alice"),
            "hello @Alice "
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
