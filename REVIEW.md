# Buzz TUI compatibility and code review — 2026-09-09

Compared the TUI's previous Buzz pin (`151317f568c9ffef63886db7051ad5966bffcd59`)
with upstream `block/buzz` main at
`bfc384855889432df4a333a0edf3080f332ee169` (fetched on the review date).
The shared-client change was then rebased onto that upstream main in an isolated
JJ workspace. All Buzz dependencies and bundled tools now use the resulting fork
revision `bca067d8cf5c84236d70ee386442879256afba2a` (`buzz-client-current`).
The older fork branch and its dependent branches remain intact.

## Findings addressed

| Severity | Finding | Resolution |
| --- | --- | --- |
| High | A cold or stale local cache could seed a replacement write that erased newer remote preferences, emoji, profile fields, contacts, or agent memory. | Read the authoritative relay before these updates; stop the write on a failed read. Profile edits preserve unrecognized metadata too. |
| High | Failed asynchronous sends removed both the optimistic message and the draft. | Return the original text, mentions, and workspace/thread context with the send result; recover into drafts without overwriting newer text. Failed disk saves remain dirty and are reported accurately. |
| High | Workspace, identity, and agent stores were truncated before replacement data was fully written. | Share one atomic, owner-only file writer with synced contents and same-directory replacement. |
| Medium | Thread parsing differed between JSON, live events, and the local cache, and from current Buzz. | Use `buzz_core::nip10` everywhere: reply-only markers are direct replies; root-only markers are top-level; malformed references do not hide subsequent valid ones. |
| Medium | Workflow updates omitted the current `expected-revision` contract. | Capture the event ID when the editor opens and send that revision on save, preserving the user's YAML if the relay rejects a conflict. |
| Medium | Already-queued live events could affect a newly selected channel or identity after its old subscription was aborted. | Tag deliveries with per-stream generations and reject obsolete deliveries. Stop invalidates refresh generations too; palette results are scoped to relay and identity. |
| Medium | Live NIP-09 deletion projection did not check the target's author. | Require matching authorship for ordinary deletes; keep relay-authorized NIP-29 moderation deletions distinct. |
| Medium | Job events were present in channel windows but absent from live projection. | Share the timeline content-kind predicate and subscribe to the job lifecycle kinds. |
| Medium | Reactions were subscribed under an `h` filter even though standard reactions and their removals have only `e` tags, and incoming reactions were ignored. | Subscribe to the standard reaction/deletion events and refresh the selected message's reaction details. |
| Medium | Terminal input did not support bracketed paste or ignore key-release events. Error paths could leave raw mode enabled. | Add literal paste handling (including multiline composer/YAML), key-release filtering, guarded terminal restoration, and panic restoration. Reject control characters in the directly painted hyperlink overlay. |
| Medium | A future-dated event could move the reconnect cursor past ordinary messages. | Bound the cursor by the current time. |
| Low | Large embedded test modules and duplicate input/storage/parsing logic made production code harder to inspect. | Extract app/client tests, centralize text insertion and private-file writes, and reuse upstream thread parsing. Give each app test its own temporary store. |
| Low | Help was a long, unscrollable list inside a narrow detail panel. | Show a concise centered help panel with everyday controls and point to the searchable command palette for other actions. |

The main implementation references are:

- [Authoritative reads and protocol updates](src/client/mod.rs): `authoritative`,
  `set_profile_field`, `set_channel_preference`, `update_workflow`.
- [Draft recovery](src/app/drafts.rs): `recover_failed_draft`, `flush_drafts`;
  [composer submission](src/app/composer.rs): `prepare_composer_message_send`.
- [Atomic storage](src/storage.rs): `write_private_file`.
- [Live delivery](src/live.rs): `LiveUpdate`, `workspace_invalidation_filters`,
  `advance_since_cursor`; [event projection and terminal handling](src/main.rs):
  `apply_live_event`, `paste_text`, `TerminalGuard`.
- [Local thread projection](src/local_relay.rs): `reply_root`, `reply_parent`;
  [workflow editor](src/app/workflows.rs): `focus_edit_workflow`.

## Compatibility and feature decisions

| Surface | Result |
| --- | --- |
| Protocol builders and types | `buzz-core` and `buzz-sdk` use the rebased fork revision, sharing the same source as transport; Cargo lock updated. |
| Authenticated transport and mobile pairing | Rebased the shared-client patch onto reviewed upstream main. All four direct Buzz crates use one URL and revision; upstream still lacks the two client crates. |
| Bundled ACP and MCP tools | Nix source and lock updated to the same revision as the protocol crates; existing launch arguments checked against current ACP configuration. |
| Channels, DMs, threads, search, feed, read-state, stars/mutes, sections | Existing TUI surfaces retained. Checked channel-window kinds, bridge filter extensions, NIP-10 behavior, and existing NIP-78 d-tags against upstream. |
| Profiles and contacts | Accept hex keys, npubs, and `nostr:` public-key URIs through the shared input parser. Updates preserve remote state. |
| Typing | Add throttled, asynchronous typing broadcasts with thread references; ignore the active identity's echo and scope received typing to the current thread. |
| Workflows | Add revision-aware edits; existing creation, triggers, inputs, and approvals remain available. |
| Notes, repositories/PRs, reminders, moderation, emoji, memory | Existing terminal surfaces remain; no protocol builder migration was required beyond the changes above. |
| Huddles, audio/video calling, screen sharing, native window/tray behavior | Intentionally excluded. Existing huddle activity rows remain readable as channel history. |
| Provider deployment, persona/team catalogs, graphical repository browsing | Separate product work, not implemented as part of this compatibility pass. Existing local managed-agent supervision and repository actions remain available. |

## Validation and limits

Regression tests cover the changed contracts, including an HTTP/in-process-cache
integration test that updates profile metadata from a cold cache. Both feature
configurations, formatting, and strict Clippy are checked. Both the default-feature and headless
suites pass 327 tests each, with two explicitly ignored tests each. A terminal smoke test
exercises startup, readable help at 80×24, literal paste, and cleanup without connecting to a production
workspace. Build output and temporary workspaces use the dedicated scratch disk.

The rebased shared-client workspace also passes 56 transport, media, WebSocket,
and pairing tests, including the local source/target pairing handshake. Workspace
formatting and strict Clippy for those crates pass. The full Buzz desktop/mobile
CI suite was not run.

The ignored authenticated live-relay smoke test requires a configured relay and
identity; it was not run against a real community. The performance benchmark is
also opt-in. No production messages were sent. Nix derivation evaluation checks
packaging wiring; it does not establish a complete static bundle build or macOS
runtime validation.

Whole-store Nostr updates remain last-writer-wins: authoritative preflight avoids
stale-cache clobbering but cannot make simultaneous multi-client writes atomic.
Workflow edits have explicit revision checks. Failed sends are recovered when
their result reaches the TUI; this is not a durable, crash-recoverable outbox.
