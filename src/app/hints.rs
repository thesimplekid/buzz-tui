use super::{App, Focus, TimelineMode};

/// A single contextual key hint shown in the status line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hint {
    pub key: &'static str,
    pub label: &'static str,
}

const fn hint(key: &'static str, label: &'static str) -> Hint {
    Hint { key, label }
}

impl App {
    /// The most relevant action hints for the current focus. The full key map
    /// is always available with `?`; these keep the status line high-signal.
    pub fn contextual_hints(&self) -> Vec<Hint> {
        match self.focus {
            Focus::Sidebar => vec![
                hint("Enter", "open"),
                hint("d", "drafts"),
                hint("n", "channel"),
                hint("m", "DM"),
                hint("y", "copy ID"),
                hint("j", "join"),
                hint("l", "leave"),
                hint("F4", "add policy"),
                hint("S", "star"),
                hint("M", "mute"),
                hint("{/}", "width"),
                hint("z", "archive"),
                hint("Del", "delete"),
            ],
            Focus::Timeline => match self.timeline_mode {
                TimelineMode::Channel => vec![
                    hint("Enter", "thread"),
                    hint("Ctrl-F", "follow"),
                    hint("PgDn", "read"),
                    hint("Ctrl-U", "up"),
                    hint(",/.", "detail"),
                    hint("Alt+↑/↓", "height"),
                    hint("c", "compose"),
                    hint("e", "edit"),
                    hint("d", "delete"),
                    hint("+", "react"),
                    hint("]", "vote"),
                ],
                TimelineMode::Search => {
                    vec![
                        hint("Enter", "open"),
                        hint("PgDn", "read"),
                        hint(",/.", "detail"),
                        hint("Alt+↑/↓", "height"),
                        hint("+", "react"),
                        hint("Esc", "back"),
                    ]
                }
                TimelineMode::Feed => vec![
                    hint("Enter", "open"),
                    hint("PgDn", "read"),
                    hint(",/.", "detail"),
                    hint("Alt+↑/↓", "height"),
                    hint("]", "vote"),
                    hint("Esc", "back"),
                ],
                TimelineMode::Pulse => {
                    vec![
                        hint("PgDn", "read"),
                        hint(",/.", "detail"),
                        hint("Alt+↑/↓", "height"),
                        hint("R", "reply"),
                        hint("S", "source"),
                        hint("+", "react"),
                    ]
                }
            },
            Focus::Composer => vec![
                hint("Enter", "send"),
                hint("Alt+Enter", "newline"),
                hint("Esc", "cancel"),
            ],
            Focus::Agents => vec![
                hint("↑/↓ PgUp/Dn", "browse"),
                hint("Enter", "start/stop"),
                hint("A", "new"),
                hint("D", "delete"),
                hint("@", "mention"),
                hint("u", "add to channel"),
            ],
            Focus::CreateAgent => vec![
                hint("Tab", "field"),
                hint("F2", "autostart"),
                hint("F3", "respond"),
                hint("F4", "thread"),
                hint("Enter", "create"),
                hint("Esc", "cancel"),
            ],
            Focus::Pulse => vec![
                hint("PgDn", "read"),
                hint(",/.", "detail"),
                hint("Alt+↑/↓", "height"),
                hint("R", "reply"),
                hint("S", "source"),
                hint("+", "react"),
            ],
            Focus::Feed => vec![
                hint("Enter", "open"),
                hint("PgDn", "read"),
                hint(",/.", "detail"),
                hint("Alt+↑/↓", "height"),
                hint("F", "filter"),
            ],
            Focus::Profile => vec![
                hint("s", "presence"),
                hint("A", "avatar"),
                hint("Enter", "edit"),
            ],
            Focus::Contacts => vec![
                hint("Enter", "DM"),
                hint("@", "mention"),
                hint("A", "add"),
                hint("D", "remove"),
            ],
            Focus::Workflows => vec![
                hint("Enter", "run"),
                hint("R", "refresh"),
                hint("A", "new"),
                hint("E", "edit"),
                hint("D", "delete"),
                hint("G/X", "approve"),
            ],
            Focus::Memory => vec![
                hint("Enter", "view"),
                hint("A", "new"),
                hint("E", "edit"),
                hint("H", "hash"),
                hint("P", "patch"),
                hint("D", "delete"),
            ],
            Focus::MemoryPatch => vec![
                hint("Tab", "field"),
                hint("Enter", "apply"),
                hint("Esc", "cancel"),
            ],
            Focus::Emoji => vec![
                hint("A", "add"),
                hint("E", "edit"),
                hint("D", "remove"),
                hint("I", "import"),
                hint("X", "export"),
            ],
            Focus::Notes => vec![
                hint("S", "source"),
                hint("A", "new"),
                hint("E", "edit"),
                hint("D", "delete"),
            ],
            Focus::Reminders => vec![
                hint("Enter", "open"),
                hint("C", "complete"),
                hint("S", "snooze"),
                hint("D", "cancel"),
                hint("Esc", "back"),
            ],
            Focus::Moderation => vec![hint("R", "refresh"), hint("D", "dismiss")],
            Focus::MessageReport => vec![hint("Enter", "submit"), hint("Esc", "cancel")],
            Focus::ReminderCreate => vec![
                hint("Tab", "preset"),
                hint("Enter", "save"),
                hint("Esc", "cancel"),
            ],
            Focus::Repos => vec![
                hint("A", "new repo"),
                hint("I", "new issue"),
                hint("P", "new patch"),
                hint("V", "pull requests"),
                hint("Esc", "back"),
            ],
            Focus::RepoPullRequests => vec![
                hint("A/X", "review"),
                hint("O/D/C", "status"),
                hint("R", "refresh"),
                hint("Esc", "back"),
            ],
            Focus::RepoIssueCreate | Focus::RepoPatchCreate => vec![
                hint("Tab", "field"),
                hint("Enter", "save"),
                hint("Esc", "cancel"),
            ],
            Focus::Workspaces => vec![
                hint("Enter", "switch"),
                hint("A", "add"),
                hint("D", "remove"),
            ],
            Focus::Drafts => vec![
                hint("Enter", "open"),
                hint("S", "send"),
                hint("D", "discard"),
                hint("Esc", "back"),
            ],
            Focus::CommandPalette => vec![
                hint("type", "filter"),
                hint("Enter", "run"),
                hint("Esc", "cancel"),
            ],
            Focus::Pairing => match self.pairing.as_ref().map(|pairing| pairing.step) {
                Some(super::PairingUiStep::Qr) => {
                    vec![hint("c", "copy code"), hint("Esc", "cancel")]
                }
                Some(super::PairingUiStep::Sas) => {
                    vec![hint("Enter/y", "codes match"), hint("n/Esc", "cancel")]
                }
                _ => vec![hint("Esc", "close")],
            },
            Focus::Confirm => vec![hint("Enter", "confirm"), hint("Esc", "cancel")],
            Focus::Help => vec![hint("Esc", "return")],
            Focus::Canvas => vec![hint("Enter", "edit"), hint("Esc", "back")],
            Focus::UserProfile => vec![hint("Enter", "DM"), hint("Esc", "back")],
            _ => vec![hint("Enter", "confirm"), hint("Esc", "cancel")],
        }
    }
}
