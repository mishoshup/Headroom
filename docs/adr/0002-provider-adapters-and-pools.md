# ADR 0002: provider adapters and per-pool state

## Status

Accepted.

## Context

Headroom started against Claude Code. Its pacing, borrow and snapshot code was
provider-neutral, but status-line parsing, hook payloads, settings paths and
hook responses were written into the binary. Antigravity CLI exposes the same
two integration points (a status-line JSON command and lifecycle hooks) with
different field names and a different response shape. It also meters Gemini
models and third-party Claude/GPT models in separate five-hour and weekly
pools.

## Decision

1. **One provider enum, two adapters.** `provider::Provider` selects Claude or
   Antigravity. Each adapter converts the vendor payload into the same
   `Usage` and `HookInput` structs. Pacing, credit, rendering and state remain
   provider-neutral.
2. **Responses are rendered at the edge.** Hooks return domain decisions
   (`Allow`, `Deny`, `Block`). `main` renders the Claude or Antigravity JSON
   shape. Providers never depend on the hook module.
3. **Antigravity state is per pool.** The status-line model selects `gemini`
   or `3p`, and the snapshot and credit live under that pool. Commands without
   a model (`borrow`, `doctor`, the panel) use the freshest snapshot;
   `HEADROOM_QUOTA_GROUP` overrides it.
4. **Explicit paths win.** `HEADROOM_STATE` and `HEADROOM_CREDIT` remain exact
   overrides. Setting either disables the per-pool split for that file.
5. **Setup owns each surface's files.** Claude keeps the plugin and
   `~/.claude/settings.json`; Antigravity writes
   `~/.gemini/antigravity-cli/settings.json` and `hooks.json`, with backups and
   idempotent JSON replacement.

## Alternatives

- **Fork the binary.** Rejected: the pacing and borrow logic is the valuable
  part, and two copies would drift.
- **A runtime plugin interface.** Rejected: two providers do not justify
  dynamic loading, and a static enum keeps the hook path allocation-free.
- **A single blended Antigravity quota.** Rejected: burning Gemini quota does
  not consume the Claude/GPT pool, so one number would be wrong and could
  unblock work that the active pool would deny.
- **One snapshot with both pools.** Rejected: the status line replaces the
  snapshot on every tick, and hooks need the pool that matches the active
  model.

## Consequences

- Adding a provider means one adapter, one response renderer, and one setup
  path; the core does not change.
- Antigravity users get the same daily allowance, borrow credit, 5-hour ceiling
  and fail-open behaviour as Claude users.
- The status line pays one small JSON parse and one state write, as before.
- Vendor payload changes are absorbed in the adapter and covered by fixtures.
