use std::collections::BTreeSet;

use super::{
    clamp_index, move_index, nostr_pubkey_uri, short_id, AgentDisplayEntry, App, Focus,
    TimelineMode,
};
use crate::client::RelayAgentInfo;
use crate::refresh::AgentRefreshResult;

pub(super) fn relay_agent_is_available_to_user(
    agent: &RelayAgentInfo,
    own_pubkey: Option<&str>,
    joined_channel_ids: &BTreeSet<String>,
) -> bool {
    let normalize = |pubkey: &str| pubkey.trim().to_ascii_lowercase();
    let own_pubkey = own_pubkey.map(normalize);

    if own_pubkey.as_deref().is_some_and(|own| {
        agent
            .owner_pubkey
            .as_deref()
            .is_some_and(|owner| normalize(owner) == own)
    }) {
        return true;
    }

    if agent.respond_to.as_deref() == Some("allowlist") {
        return own_pubkey.as_deref().is_some_and(|own| {
            agent
                .respond_to_allowlist
                .iter()
                .any(|pubkey| normalize(pubkey) == own)
        });
    }

    agent.respond_to.as_deref() == Some("anyone")
        && agent
            .channel_ids
            .iter()
            .any(|channel_id| joined_channel_ids.contains(channel_id))
}

impl App {
    /// The label of a relay directory agent authored by `pubkey` whose
    /// verified NIP-OA owner is the current user.
    pub(super) fn owned_agent_label(&self, pubkey: &str) -> Option<String> {
        let own_pubkey = self
            .native_relay_client()
            .ok()
            .map(|client| client.public_key_hex())?;
        self.relay_agents
            .iter()
            .find(|agent| {
                agent.pubkey.eq_ignore_ascii_case(pubkey)
                    && agent.owner_pubkey.as_deref() == Some(own_pubkey.as_str())
            })
            .map(|agent| agent.name.clone())
    }

    pub async fn add_selected_agent_to_channel(&mut self) {
        let Some((pubkey, label)) = self
            .selected_agent_entry()
            .map(|agent| (agent.pubkey.clone(), agent.name.clone()))
        else {
            self.status = "Select a relay agent to add to a channel".to_string();
            return;
        };
        let Some(channel) = self.selected_sidebar_channel_for_management() else {
            return;
        };

        match self
            .add_channel_member_native(&channel.id, &pubkey, Some("bot"))
            .await
        {
            Ok(_) => {
                self.refresh_selected_channel_details().await;
                self.status = format!("Added {label} to #{} as bot", channel.name);
            }
            Err(error) => self.status = format!("add agent: {error}"),
        }
    }

    pub fn focus_agents(&mut self) {
        self.focus = Focus::Agents;
        self.relay_agents_refresh_requested = true;
    }

    /// Consume the one-shot relay-directory refresh request.
    pub fn take_relay_agents_refresh_request(&mut self) -> bool {
        std::mem::take(&mut self.relay_agents_refresh_requested)
    }

    pub fn apply_agent_refresh_result(&mut self, result: AgentRefreshResult) {
        match result.agents {
            Ok(mut agents) => {
                agents.sort_by(|left, right| left.name.cmp(&right.name));
                self.relay_agents = agents;
                let agent_count = self.agent_count();
                clamp_index(&mut self.selected_agent, agent_count);
            }
            Err(error) => {
                self.status = format!("relay agents: {error}");
            }
        }
        if let Ok(metrics) = result.metrics {
            self.agent_turn_metrics = metrics;
        }
    }

    pub fn insert_selected_agent_mention(&mut self) {
        if self
            .selected_agent_entry()
            .is_some_and(|agent| !self.relay_agent_is_available(agent))
        {
            self.status = "This relay agent is not available to the current identity".to_string();
            return;
        }
        let Some((pubkey, label)) = self.selected_agent_mention_identity() else {
            self.status = "Select an agent to mention".to_string();
            return;
        };
        if self.timeline_mode == TimelineMode::Pulse {
            self.status = "Agent mentions are for channel messages".to_string();
            return;
        }
        if self.active_channel().is_none() {
            self.status = "No channel selected".to_string();
            return;
        }
        if nostr_pubkey_uri(&pubkey).is_none() {
            self.status = format!("agent {} has an invalid pubkey", short_id(&pubkey));
            return;
        }
        self.append_composer_mention(&label, &pubkey);
        self.focus = Focus::Composer;
        self.status = format!("Mentioned agent {label}");
    }

    pub(super) async fn open_selected_agent_dm(&mut self) {
        let Some(agent) = self.selected_agent_entry().cloned() else {
            self.status = "No agent selected".to_string();
            return;
        };
        if !self.relay_agent_is_available(&agent) {
            self.status = "This relay agent is not available to the current identity".to_string();
            return;
        }
        self.open_dm_pubkey(&agent.pubkey).await;
    }

    pub fn agent_count(&self) -> usize {
        self.agent_entries().len()
    }

    pub fn move_agent_selection(&mut self, delta: isize) {
        let agent_count = self.agent_count();
        move_index(&mut self.selected_agent, agent_count, delta);
    }

    pub fn agent_entries(&self) -> Vec<&RelayAgentInfo> {
        let (available, unavailable) = self.partitioned_relay_agents();
        let mut entries = Vec::with_capacity(available.len() + unavailable.len());
        entries.extend(available);
        entries.extend(unavailable);
        entries
    }

    pub fn agent_display_entries(&self) -> Vec<AgentDisplayEntry<'_>> {
        let (available, unavailable) = self.partitioned_relay_agents();
        let mut entries = Vec::with_capacity(available.len() + unavailable.len() + 4);

        entries.push(AgentDisplayEntry::Header("Available relay agents"));
        if available.is_empty() {
            entries.push(AgentDisplayEntry::Empty(
                "No relay agents available to this identity",
            ));
        } else {
            entries.extend(available.into_iter().map(AgentDisplayEntry::Entry));
        }

        entries.push(AgentDisplayEntry::Header("Other announced agents"));
        if unavailable.is_empty() {
            entries.push(AgentDisplayEntry::Empty("No unavailable relay agents"));
        } else {
            entries.extend(unavailable.into_iter().map(AgentDisplayEntry::Entry));
        }

        entries
    }

    pub fn selected_agent_display_index(&self) -> Option<usize> {
        let mut selectable_index = 0;
        for (display_index, entry) in self.agent_display_entries().into_iter().enumerate() {
            if matches!(entry, AgentDisplayEntry::Entry(_)) {
                if selectable_index == self.selected_agent {
                    return Some(display_index);
                }
                selectable_index += 1;
            }
        }
        None
    }

    pub fn selected_agent_entry(&self) -> Option<&RelayAgentInfo> {
        self.agent_entries().into_iter().nth(self.selected_agent)
    }

    pub(crate) fn selected_owned_agent_identity(&self) -> Option<(String, String)> {
        let agent = self.selected_agent_entry()?;
        let own_pubkey = self.own_pubkey_hex()?;
        if agent
            .owner_pubkey
            .as_deref()
            .is_some_and(|owner| owner.eq_ignore_ascii_case(&own_pubkey))
        {
            Some((agent.pubkey.clone(), agent.name.clone()))
        } else {
            None
        }
    }

    pub(crate) fn selected_agent_mention_identity(&self) -> Option<(String, String)> {
        let agent = self.selected_agent_entry()?;
        if self.relay_agent_is_available(agent) {
            Some((agent.pubkey.clone(), agent.name.clone()))
        } else {
            None
        }
    }

    pub(super) fn available_relay_agents(&self) -> impl Iterator<Item = &RelayAgentInfo> {
        self.relay_agents
            .iter()
            .filter(|agent| self.relay_agent_is_available(agent))
    }

    fn partitioned_relay_agents(&self) -> (Vec<&RelayAgentInfo>, Vec<&RelayAgentInfo>) {
        let own_pubkey = self.own_pubkey_hex();
        self.relay_agents.iter().partition(|agent| {
            relay_agent_is_available_to_user(agent, own_pubkey.as_deref(), &self.joined_channel_ids)
        })
    }

    pub(crate) fn relay_agent_is_available(&self, agent: &RelayAgentInfo) -> bool {
        let own_pubkey = self.own_pubkey_hex();
        relay_agent_is_available_to_user(agent, own_pubkey.as_deref(), &self.joined_channel_ids)
    }
}
