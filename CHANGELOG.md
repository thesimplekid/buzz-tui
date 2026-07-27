# Changelog

All notable changes to `buzz-tui` will be documented in this file.

## Unreleased

- Added a default-on, persistent embedded Nostr relay for instant local-first
  display reads with authenticated background synchronization.
- Isolated LMDB caches by upstream relay and identity, using owner-only
  directories and an in-process duplex transport with no listening port.
- Added `--no-local-relay`, `--local-relay-dir`, and
  `BUZZ_TUI_LOCAL_RELAY_DIR`, sync-state UI, cache diagnostics, write-through
  handling, parity fixtures, and reproducible cold/warm benchmarks.
- Explicitly selects the AWS-LC Rustls crypto provider at startup when the
  client and embedded-relay dependency trees also compile Ring.
- Keeps optimistically sent messages visible while stale relay snapshots race
  with write confirmation, preventing send-time timeline flicker.
- Keeps thread replies out of stream channel rows before channel-window
  metadata arrives, showing only the root's derived reply-count badge, and
  deduplicates inclusive live-subscription replays so the count stays stable.
- Prefetches bounded history for every joined channel with two background
  workers, then refreshes inactive channel heads every minute.
- Distinguishes partial upstream query failures as `local degraded`, reserves
  `local offline` for sync passes with no successes, and surfaces the latest
  failure reason in the status area.
- Prevents freshly re-signed but semantically unchanged channel-window
  metadata from creating a refresh loop and logs privacy-safe filter shapes for
  failed upstream queries.
- Routes local-read demand through a relay-owned synchronization coordinator
  that prioritizes active channels, deduplicates scopes, caps aggregate upstream
  work at four requests, and syncs identical scopes at most every 30 seconds.

## 0.1.0 - 2026-07-25

- Extracted the client-backed Ratatui application from the Buzz monorepo.
- Pinned all Buzz protocol and transport crates to one exact Git revision.
- Added standalone Cargo, Nix, CI, and release-bundle configuration.
- Release bundles include compatible `buzz-acp` and `buzz-dev-mcp` sidecars
  built from the same Buzz revision.
