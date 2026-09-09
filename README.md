# buzz-tui

`buzz-tui` is a standalone Ratatui terminal client for Buzz. It uses
`buzz-client` for authenticated relay transport and supervises local ACP
harness processes for agents:

- Persistent local-first Nostr reads for channels, messages, profile, notes,
  emoji, workflows, memory, and workspace state, with authenticated Buzz
  synchronization and authoritative upstream writes.
- A TUI-owned local managed-agent store plus built-in runtime templates for
  Goose, Codex, and Claude Code.
- `buzz-acp` for local agent harnesses. The TUI can start and stop local ACP
  harness processes from managed-agent records or directly from discovered
  Goose, Codex, and Claude Code runtimes.

This keeps the terminal app independent of the `buzz` CLI binary while sharing
the relay event model and authenticated transport from one exact
[Buzz revision](Cargo.toml).

## Run

Build the TUI:

```bash
cargo build --locked
```

Then run it against a relay. `buzz-acp` must be on `PATH`, or supplied with
`--acp-bin`:

```bash
just run --relay http://localhost:3000
```

On first launch, the terminal setup flow asks for the relay and lets you either
generate a new identity or import an existing `nsec`/hex key. Generated keys
must be backed up before setup continues. Buzz stores the identity in the OS
keyring when available and falls back to a user-only `tui-identity.key` file.
`BUZZ_PRIVATE_KEY` remains supported and overrides the persisted identity for
that process without replacing it.

Or run the binary directly:

```bash
BUZZ_RELAY_URL=http://localhost:3000 \
cargo run --locked -- \
  --acp-bin /path/to/buzz-acp \
  --mcp-command /path/to/buzz-dev-mcp
```

## Releases and compatibility

All Buzz crates in `Cargo.toml` are pinned to the same full Git commit ID.
GitHub releases include fully statically linked Linux bundles for x86_64 and
aarch64, plus a `SHA256SUMS` file. Each bundle contains compatible builds of:

- `buzz-tui`: the terminal client.
- `buzz-acp`: the local agent harness launched by the TUI.
- `buzz-dev-mcp`: the optional development MCP server exposed to agents.

The flake locks the sidecar source and verifies that its revision matches the
Buzz dependency revision in `Cargo.toml`.

### Install a release

Set the release version and detect the current Linux architecture:

```bash
VERSION=0.1.0 # Replace with the release version to install.
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64 | aarch64) ;;
  arm64) ARCH=aarch64 ;;
  *) echo "Unsupported architecture: $ARCH" >&2; exit 1 ;;
esac
```

Download the bundle and checksums from the matching GitHub release:

```bash
BASE_URL="https://github.com/thesimplekid/buzz-tui/releases/download/v${VERSION}"
curl -fLO "${BASE_URL}/buzz-tui-${VERSION}-${ARCH}.tar.gz"
curl -fLO "${BASE_URL}/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
```

Extract all three executables into a directory on `PATH`:

```bash
mkdir -p "$HOME/.local/bin"
tar -xzf "buzz-tui-${VERSION}-${ARCH}.tar.gz"
install -m755 buzz-tui buzz-acp buzz-dev-mcp "$HOME/.local/bin/"
export PATH="$HOME/.local/bin:$PATH"
```

Run the complete bundle against a Buzz relay:

```bash
buzz-tui \
  --relay https://your-buzz-relay.example \
  --acp-bin buzz-acp \
  --mcp-command buzz-dev-mcp
```

`--acp-bin` may be omitted when `buzz-acp` is on `PATH`.
`--mcp-command` is optional; omit it if agents should not receive the
development MCP tools. Agent runtimes such as Goose, Codex, or Claude Code
must still be installed and authenticated separately.

To build the same bundle locally:

```bash
just release
tar -tzf result/buzz-tui-*.tar.gz
```

Source releases and issue tracking live at
[thesimplekid/buzz-tui](https://github.com/thesimplekid/buzz-tui). See
[CONTRIBUTING.md](CONTRIBUTING.md) for development checks and
[CHANGELOG.md](CHANGELOG.md) for release notes.

Useful options:

- `--relay`: HTTP relay URL; converted to `ws://` or `wss://` for `buzz-acp`.
- `--acp-bin`: path to the `buzz-acp` harness.
- `--mcp-command`: optional MCP server command exposed to started agents.
  Overrides any agent or runtime-specific MCP default.
- `--agent-key id=value`: private key override for one ACP entry. With managed
  agents, `id` is the agent pubkey; in runtime fallback mode, it is a runtime ID
  such as `goose`, `codex`, or `claude`.
- `--agent-auth-tag id=value`: auth tag override for one ACP entry. This can be
  repeated alongside `--agent-key`.
- `--refresh-interval`: seconds between non-blocking safety refreshes (default
  60). Active reads and live subscriptions synchronize independently; set this
  to `0` to disable the safety poll.
- `--no-local-relay`: use the original direct-upstream read path.
- `--local-relay-dir`: cache root, also configurable with
  `BUZZ_TUI_LOCAL_RELAY_DIR`.
- `--workspace-store`: path to the local TUI workspace list. Defaults to
  `$BUZZ_TUI_WORKSPACES`, then `$XDG_CONFIG_HOME/buzz/tui-workspaces.json`,
  then `~/.config/buzz/tui-workspaces.json`.
- `--identity-file`: fallback identity path when the OS keyring is unavailable.
  Defaults to `$BUZZ_TUI_IDENTITY_FILE`, then the Buzz directory under
  `$XDG_CONFIG_HOME` or `~/.config`.

`--acp-bin` may also point at an externally supplied ACP wrapper. The TUI passes
the normal managed-agent arguments and environment through to that command;
process containment and host-path policy remain the wrapper operator's
responsibility.

## Local relay cache

The embedded relay is enabled by default. Display reads return immediately from
an identity-scoped LMDB database and register their data scopes with a
relay-owned synchronization coordinator. The coordinator prioritizes active
channels, deduplicates demand, and synchronizes an identical scope at most once
per 30 seconds. At most four upstream sync requests run at once, including no
more than two background channel workers. Accepted live and backfill events are
signature-checked before storage. Writes, Blossom uploads, moderation, and
administrative operations remain authoritative at the configured Buzz relay.
An accepted event is cached and broadcast locally only after upstream
acceptance; this cache is **not an offline write queue**.

After joined channels are discovered, two low-priority workers prefetch their
message, thread, edit, reaction, and deletion history without requiring channel
navigation. Initial backfills are paginated up to 10,000 events per channel;
completed channels receive a lightweight head sync every minute. This work is
identity- and relay-scoped and does not mirror unrelated public channels.

The status bar shows `local cached`, `local syncing`, `local online`, `local
degraded`, or `local offline`. `Degraded` means at least one request succeeded
while another failed; `offline` means that no request in the latest sync pass
succeeded. Cached navigation remains available in either state. The status
area reports the latest upstream failure, and `relay.log` retains the details.
A cold cache shows the normal empty/loading state until the first background
sync notification redraws the affected views.

The default cache root is the platform cache directory:

- Linux: `$XDG_CACHE_HOME/buzz-tui/local-relay`, or
  `~/.cache/buzz-tui/local-relay`.
- macOS and Windows: the corresponding per-user platform cache directory.

Each child database is named with a SHA-256 hash of the normalized upstream
relay URL and active identity pubkey. Directories are owner-only on Unix, so
identities and relays never share an event store. `relay.log` in that namespace
records initialization, sync state, reconnects, and accepted cache writes
without credentials. Initialization fallback is reported in the status area
and on stderr.

If the database cannot be initialized, the TUI warns and continues in direct
mode without deleting or replacing cache data. To clear the cache manually,
quit `buzz-tui` and remove the cache root (or only the intended hashed
namespace). Use `--local-relay-dir` when an operator-managed location or
separate lifecycle is preferred.

Performance methodology and reproducible results are in
[LOCAL_RELAY_BASELINE.md](LOCAL_RELAY_BASELINE.md).

## Compatibility

Transport, pairing, protocol types, event builders, and bundled agent tools use
one revision of the `thesimplekid/buzz` fork, rebased onto the reviewed upstream
main. The exact revision is recorded in `Cargo.toml` and `flake.lock`. Upstream
does not yet contain the shared transport and pairing crates. See
[the compatibility review](REVIEW.md) for the comparison, changes, feature
decisions, and validation limits.

## Controls

- `Ctrl-P` / `:`: open the command palette. This is the primary way to discover
  and run actions; type familiar phrases such as `create channel`, `show
  details`, `backup key`, or `switch workspace`.
- Run `Pair mobile device` from the command palette to transfer the active
  workspace and identity to Buzz mobile over NIP-AB. Scan the terminal QR code
  or press `c` to copy its pairing code, then confirm the six-digit security
  code on both devices.
- `?`: show the in-app help panel.
- `W`: open the workspace switcher. Press `Enter` to switch relays, `A` to add
  `name http://relay` or a relay URL, and `D` to remove a selected inactive
  workspace.
- `Tab` / `Shift+Tab`: move focus. While creating a channel or agent, cycle
  forward or backward through the form fields.
- The detail and agent panels start collapsed. Use the command palette to
  toggle either panel or reset the layout. Panel visibility and sizes persist
  across launches and workspaces; views that require a detail panel reveal it
  temporarily.
- `Up` / `Down`: move within the focused panel.
- `Enter`: open a channel, open a thread, send the composer, or toggle the
  selected ACP runtime.
- `y`: copy the selected timeline/feed/Pulse message body to the terminal
  clipboard.
- `y`: while the sidebar is focused, copy the selected conversation's full
  channel ID to the terminal clipboard. The full ID is also shown in the
  channel detail panel, including for DMs.
- Click an underlined attachment/link label in the Message panel to copy its
  complete URL through OSC 52 to the local terminal clipboard, then paste it
  into a local browser. Hold `Shift` while dragging to select terminal text
  while mouse handling is enabled.
- `Esc`: leave a thread, or return focus to the sidebar.
- `/`: focus search. Type a query and press `Enter` to run it; press `Enter`
  on a search result to open its thread when the result includes a channel id.
- `O`: search visible channels by name. Type a query and press `Enter`, then
  use `Up` / `Down` and `Enter` to open a result without replacing the normal
  sidebar context.
- `n`: create a channel. Use `Tab` to move through name, type, visibility,
  expiry, and description; `F2` cycles stream/forum, `F3` cycles open/private,
  `F4` cycles permanent/7 days/1 day/1 hour, and `Enter` creates it.
- `m`: open a direct message. Type a hex pubkey or npub and press `Enter`.
- `v`: load the selected channel canvas. Press `Enter` while viewing to edit;
  press `Enter` while editing to save.
- `w`: load workflows for the active channel. Use `Up` / `Down` to select a
  workflow, `Enter` to trigger it with `{}`, `I` to trigger with JSON inputs,
  `G` to grant an approval token, `X` to deny one, `A` to create YAML, `E` to
  edit YAML, and `D` to delete it. While editing YAML, arrow keys move the
  cursor, `Alt+Enter` inserts a newline, `F2` loads a scheduled digest template,
  `F3` loads a webhook digest template, and `F4` restores the basic starter
  template.
- `f`: load the feed inbox into the main timeline. Use `Up` / `Down` to move
  through items and `Enter` to open the referenced thread when the event
  includes a channel id.
- `F`: cycle the feed filter through all, mentions, needs-action, activity, and
  agent activity.
- `T`: load the Pulse timeline from recent kind-1 notes published by your
  selected Pulse source. Use `Up` / `Down` to move through notes.
- `S`: while Pulse is focused, cycle Pulse source through people you follow,
  your own notes, and managed-agent notes.
- `c`: while Pulse is active, compose a new social note instead of a channel
  message.
- `R`: while Pulse is active, reply to the selected note.
- `N`: load your long-form notes. Use `Up` / `Down` to move through note
  previews.
- `A` / `E` / `D`: when the notes panel is focused, create, edit, or delete a
  long-form note. The editor uses `Tab` / `Shift+Tab` to move through slug,
  title, summary, tags, and body fields.
- `G`: load NIP-34 repository announcements. Use `Up` / `Down` to move through
  announcements.
- `A`: when the repos panel is focused, announce or update a repository. The
  editor uses `Tab` / `Shift+Tab` to move through id, name, description, clone
  URLs, web URL, and relay fields.
- `M`: load decrypted memory for the selected managed agent. Select a managed
  agent in the ACP runtime panel first; use `Up` / `Down` to move through
  memory slugs. Use `A` to create a memory, `E` to edit the selected memory,
  and `D` to tombstone it.
- `Y`: load the custom emoji palette. My emoji are listed first, followed by
  workspace emoji from other members. Press `Enter` to react to the selected
  timeline/feed/Pulse item with the selected custom emoji.
- `A` / `I` / `D`: when the emoji panel is focused, add/update your emoji with
  `shortcode` and image URL fields, import a JSON emoji file, or remove the
  selected emoji from your own set. In the import prompt, `F2` toggles merge vs
  replace mode.
- `P`: load your profile. Use `Up` / `Down` to select display name, about,
  avatar URL, or NIP-05; press `Enter` to edit and `Enter` again to save.
- `A`: when the profile panel is focused, upload an avatar image through the
  relay media endpoint and save the returned URL on your profile.
- `s`: when the profile panel is focused, cycle your presence through online,
  away, and offline, then refresh the relay presence snapshot.
- `C`: load your contact list. Use `Up` / `Down` to select a contact,
  `Enter` to open a DM, or `@` to insert the selected contact into the channel
  composer as a visible `@name` mention with a separate event `p` tag.
- `A` / `D`: when the contacts panel is focused, add a contact with
  `pubkey [relay_url] [petname]` or remove the selected contact.
- `U`: view a user profile. From the timeline, feed, Pulse, or contacts panel
  this opens the selected author/contact profile; elsewhere it opens a pubkey
  or display-name lookup prompt. Press `Enter` on a viewed profile to open a
  DM.
- `o`: toggle the sidebar between joined conversations and open channels.
- `j`: when the sidebar is focused, join the selected channel.
- `l`: when the sidebar is focused on joined conversations, leave the selected
  channel.
- `h`: when the sidebar is focused on joined conversations, hide the selected
  DM.
- `S` / `M`: when the sidebar is focused, star or mute the selected
  conversation through Desktop-compatible NIP-78 channel preference state.
- The sidebar keeps conversations in stable alphabetical order within starred,
  custom-section, channel, forum, and DM groups. New messages update unread
  state without moving the conversation.
- `A` / `V`: when the sidebar is focused on a channel, assign it to a custom
  section or remove it from its section. Assignment accepts an existing section
  name/id or creates a new section from the typed name. Section assignments are
  shown as sidebar `[section]` markers.
- `Space`: when the sidebar is focused, toggle the selected conversation between
  read and unread. Marking read advances NIP-RS read-state; forcing unread is a
  local TUI override because relay read-state only moves forward.
- `E` / `D`: when the sidebar is focused on a channel, update its name or
  description.
- `t` / `p`: when the sidebar is focused on a channel, set its topic or
  purpose.
- `u`: when the sidebar is focused on a channel, add a member. Input accepts
  `pubkey` or `pubkey role`.
- `x`: when the sidebar is focused on a channel, remove a member by pubkey.
- `z` / `Z`: when the sidebar is focused on a channel, archive or unarchive it.
- `c`: focus the composer. Typing is broadcast at most once every three seconds
  per channel/thread, without blocking input.
- Bracketed paste inserts text without triggering shortcuts or sending messages.
  Multiline composer text and workflow YAML retain their line breaks.
- Failed sends recover the original text and mentions into the original
  channel/thread draft, preserving any newer text. Review the draft before
  retrying when the relay reports an unknown delivery outcome.
- Composer text is remembered per workspace, channel, and thread, persists
  across restarts in the workspace store, and shows a `draft` marker in the
  sidebar (`drafts:N` when a conversation has more than one). With that
  conversation selected in the sidebar, press `d` to open its drafts and see
  the saved text and thread context. `Enter` opens a draft in its channel, `S`
  sends it (confirmed), and `D` discards it (confirmed). The complete drafts
  inbox is also available from the command palette ("Open drafts").
- Spoilers use the desktop's `||text||` syntax (and lone-`||` block delimiters).
  Timeline previews mask spoiler content; the Message detail panel reveals it
  with a `▒` marker.
- Channel timelines load through relay-assembled NIP-CW windows when the relay
  supports them: replies stay in threads, roots show a cyan `↳N` reply badge
  that updates live, and `PageUp` pages older history with relay-signed
  cursors. Relays without window support fall back to plain history queries.
- `B`: attach one or more files to the selected channel/thread. Type
  whitespace-separated paths and press `Enter`; current composer text is used
  as the optional caption.
- `I`: compose a code diff event for the selected channel/thread. The editor
  uses `Tab` / `Shift+Tab` to move through repo URL, commit SHA, optional file,
  optional description, and diff body.
- `e`: when the timeline is focused, edit the selected message in the composer.
- `d`: when the timeline is focused, delete the selected message.
- `+` / `-`: when the timeline is focused, add or remove a default `+`
  reaction on the selected message.
- `]` / `[`: when the timeline or feed is focused, upvote or downvote the
  selected forum post/comment.
- `a`: focus the ACP runtime panel and show the selected agent's log/details.
- `Enter`: when the ACP runtime panel is focused, start or stop the selected
  runtime. Local harness exits show the last exit code or signal in the detail
  panel.
- `A`: when the ACP runtime panel is focused on a runtime template, create a
  managed agent from it. Type a name, optionally set model, system prompt, and
  max output token fields with `Tab`, choose its response policy with `F3`,
  optionally enter allowlist pubkeys, toggle start-on-launch with `F2`, toggle
  threaded direct mentions with `F4`, cycle thinking effort with `F5`, and
  press `Enter`. Thinking effort and token limits are forwarded to harnesses
  through their normalized env vars (`BUZZ_AGENT_*`, `GOOSE_*`).
- `D`: when the ACP runtime panel is focused on a managed agent, stop it if
  needed and delete its local record.
- `s`: when the ACP runtime panel is focused, toggle start-on-launch for the
  selected managed agent.
- `@`: when the ACP runtime panel is focused on a managed agent, insert that
  agent into the channel composer as a visible `@name` mention with a separate
  event `p` tag.
- `r`: refresh channels, messages, and feed.
- `q` / `Ctrl-C`: quit.

## Current Surface

The first terminal surface covers the core collaborative loop:

- joined channel list, open channel discovery, and channel browser search;
- channel creation with type, visibility, and description fields;
- channel joins, leaves, metadata, member summaries, archive/unarchive, topic,
  purpose, and member add/remove writes;
- channel canvas view/edit;
- channel workflow list, run preview, create/update/delete, starter/digest YAML
  templates, default trigger, JSON input trigger, and approval grant/deny;
- own long-form note previews and create/update/delete;
- current profile view/edit, avatar upload, presence snapshots, and presence
  updates;
- contact-list previews and writes, preserving the current list while
  adding/updating or removing one contact at a time;
- contact-driven DM opens, DM list, DM creation/opening, and DM hiding;
- NIP-AB mobile pairing with pairing-relay discovery, terminal QR/code display,
  SAS verification, and encrypted identity transfer;
- selected author/contact profile lookup plus manual display-name lookup;
- global repository announcement discovery and create/update;
- message timeline and thread view;
- message search from relay Nostr filters, with result-thread opens through
  normalized `channel_id` fields;
- feed inbox views from relay queries, including `mentions`, `needs_action`,
  `activity`, and `agent_activity` filters;
- feed-result thread opens through normalized `channel_id` fields;
- Pulse people, mine, and managed-agent timelines from direct relay social and
  contact queries;
- Pulse social note publish/reply through direct relay events;
- Pulse note upvote/unlike through reaction events;
- message sending through direct relay events, with thread replies resolved
  from the parent event;
- local channel/thread draft preservation around the composer, keyed by TUI
  workspace and visible through sidebar `draft` markers;
- NIP-RS read-state sync through direct relay app-data events, with local
  manual-unread overrides for sidebar `new` markers;
- Desktop-compatible NIP-78 channel star/mute sync through
  direct relay app-data events, visible as sidebar `star` and `muted` markers;
- Desktop-compatible NIP-78 custom channel section reads/writes through
  direct relay app-data events, visible as sidebar `[section]` markers;
- file attachments, code diff messages, edits, deletes, reactions, and forum
  votes through direct relay events;
- channel name/description/topic/purpose/member/policy updates through direct
  relay events;
- selected-message reaction counts and feed previews from relay queries;
- local ACP harness toggles from the TUI managed-agent store and built-in
  runtime templates;
- selected managed-agent details and log tail from TUI-managed process state;
- selected managed-agent memory listing, reads, writes, patches, and tombstones
  through encrypted engram events, using the selected managed agent's stored key
  and auth tag;
- custom emoji workspace palette, add/update/import/remove, export, and
  reactions through direct relay events;
- managed-agent creation, deletion, and start-on-launch toggles through the
  local TUI store, including optional model, system prompt, response policy,
  response allowlist, and start-on-launch flags;
- managed-agent composer mentions using visible `@name` text plus separate
  mention `p` tags, matching the desktop client;
- runtime template toggles for known local ACP adapters.

## Integration Notes

Read-state uses the same NIP-78/NIP-RS event surface as Desktop:

The TUI merges fetched contexts into its workspace file as a cache and publishes
channel read frontiers when a conversation is opened or explicitly marked read.
Manual unread markers stay local because NIP-RS timestamps are monotonic.

Channel stars and mutes also use Desktop-compatible NIP-78 encrypted app data:

The payloads use the existing Desktop d-tags, `channel-stars` and
`channel-mutes`, so either client can update the same sidebar preferences.

Custom channel sections use the same encrypted app-data path and d-tag as
Desktop:

The TUI currently renders section assignments in the flat sidebar.

Managed-agent records are stored in a TUI-owned local JSON file. New agents'
private keys are stored in the OS keyring when one is available (the
`system-keyring` cargo feature, enabled by default); the JSON record then only
holds a `@keyring` sentinel. Headless builds can disable the feature with
`--no-default-features` to keep keys in the file. On startup, the TUI starts
records marked `start_on_launch` directly through the local ACP supervisor.
When records exist, it launches those configured agents with their stored
relay URL, ACP command, runtime command/args, MCP command, private key,
auth tag, system prompt, and timeout. Runtime templates remain visible alongside
managed records so users can create additional managed agents or launch ad hoc
local harnesses.

Every spawned harness carries a `BUZZ_TUI_AGENT=<pid>` environment marker. On
Linux, startup sweeps `/proc` for harness process groups whose owning TUI
process no longer exists and reaps them, mirroring the desktop's stale-harness
cleanup. The agents panel also shows recent decrypted NIP-AM turn metrics
(kind 44200) — model, token counts, cost, and stop reason — for managed agents
owned by the active key.

Restore failures are shown in the TUI status line after startup, and the
selected managed-agent details panel includes the last recorded lifecycle
error.
Local ad hoc ACP harnesses also retain the last observed exit reason from the
process supervisor, so a runtime that exits unexpectedly shows its exit code,
signal, or wait error in the details panel.
Press `s` in the agents panel to toggle whether the selected managed agent is
started automatically on future TUI launches.

The remaining Desktop-specific gap is full process supervision parity: Desktop
still has richer provider-backed deployment, persona/team integration, and
native OS integration under `desktop/src-tauri/src/managed_agents`. Those should
move behind shared local abstractions incrementally so `buzz-tui` can consume
them the same way it consumes channels and messages today.
