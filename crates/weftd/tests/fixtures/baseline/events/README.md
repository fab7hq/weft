# Frozen event sequences

Real hook and weftd events from HostLab samples on the v0.9 baseline (weft `8602bc0`, candidate `20261215T151957Z`), with a few from earlier candidates where the baseline holds none. Each sequence has a `manifest.json` and one folder per case.

| Sequence | Claude Code | Codex | Grok Build | Antigravity |
| --- | --- | --- | --- | --- |
| first-launch | captured | captured | captured | unavailable: no hook before the first prompt; SessionStart comes after it |
| ready-then-dialog | unavailable: no hook for the dialog (captured) | unavailable: no hook for the dialog | unavailable: no hook for the dialog | unavailable: no ready or dialog hook (captured) |
| quiet-work | captured | captured | captured | captured |
| interruption | captured | captured (server, no hook) | unavailable: Ctrl+C sent no StopCancelled | unavailable: Esc sends no Stop |
| question | captured | not captured yet | captured | not captured yet |
| permission | captured¹ | captured¹ | captured¹; the prompt names the lead, not the subagent | unavailable: no permission hook |
| error | captured | captured (server, no hook) | captured | captured |
| reconnect | not captured yet | not captured yet | not captured yet | not captured yet |
| late-child-report | captured² | captured² | captured² | captured² |
| exit | captured | captured; no SessionEnd hook, process exit only | captured | captured; no SessionEnd hook, process exit only |

¹ From candidate `20261212T185422Z` (weft `0d0fce8a`): HostLab grants every permission, so only subagents' prompts were ever kept.
² e2e tier (Meta's models); the rest ran on the local tier.

## Files

- `manifest.json`: per harness, `captured`, `unavailable` (with what is `missing`) or `not_captured`; then each case's source sample, its revision, its ordered `events` and two expectation columns.
- `<case>/hooks.jsonl`: each hook as the harness sent it to `weft signal` (args and payload).
- `<case>/receipts.jsonl`: weftd's own receipts, where the lane kept no hook payloads.
- `<case>/weftd.jsonl`: weftd's protocol events to the lab client, trimmed to the pane, turn, delivery and card fields.

`t_ms` counts from the sample's first weftd event. Strings over 600 characters are cut. Pane tokens are `<redacted>`; no credentials are kept.

## Expectations

`observed` is what baseline weftd did, read from `weftd.jsonl`: the turn shown, what it typed and whether a working turn followed, and whether it raised Needs You (a `waiting` pane or an `asks_you` card). `note` says the same in words.

`contract` is what the v0.9 pane contract requires, kept apart from it:

- `delivery`: `allow_once_if_verified` (deliver once only where the profile verifies the signal as input readiness, confirmed by `confirm_by`), `hold` (keep the message visible and unsent), `none` (nothing to deliver), `invalidate` (drop send authority; never retry).
- `attention`: `needs_you` (raise once, with reason and source, and clear on its resolution), `none`, `uncertain` (show the last confirmed state or an unconfirmed send; no Needs You), `clear`.

`explicit_event` names the event the contract relies on; `null` means none exists.
