# Conversation fixtures

One transcript per harness, as the harness wrote it in HostLab (the local
model, a scripted session: a reply, a shell step that succeeds, one that
fails, a long paste, an interrupt), trimmed: every entry kept in order,
strings past 300 characters cut, the signed-in account's ids replaced. Each
is the release its harness file's `[conversation]` `verified` names, and
`src/conversation.rs` tests it.

| File | Release | Entries drawn | Entries not drawn |
| --- | --- | --- | --- |
| `claude-code.jsonl` | Claude Code 2.1.296 | `user` with `origin.kind = human` (the person); `assistant` text blocks (replies); `assistant` `tool_use` blocks (steps); `user` `tool_result` blocks (outcomes) | thinking, attachments, `system`, `mode`, `permission-mode`, `file-history-snapshot`, `last-prompt`, `ai-title`, the interruption's `user` text |
| `codex.jsonl` | codex-cli 0.162.1 | `event_msg` `item_completed` with `UserMessage`, `AgentMessage`, `CommandExecution` (its status says failed) | `session_meta`, `response_item` (the model's input), `Reasoning`, `turn_context`, `world_state`, `token_count`, `task_started`, `task_complete` |
| `grok.jsonl` | Grok Build 2.0.31 | `user` text inside `<user_query>` lines (the person, and what starts an approved plan); `assistant` text blocks (replies); `assistant` `tool_use` blocks (steps, with no outcome) | what is beside `<user_query>`, such as an attached skill |

`../steps/` has the lines that a step's message left in each harness's own file: a goal and a review, or
Antigravity's `/grill-me`, recorded with a scripted model (Claude Code 2.1.347, codex-cli 0.177.4, Grok Build 2.0.31,
agy 1.5.30).

`stand-in.jsonl` is no harness's: the record of the tests' stand-in apps, as `harness::fixture::RECORD` reads it.

Antigravity has none: its transcript gives a command's result only as free
text, joined to its call by nothing.

**A new release** is checked by hand by a maintainer: record a session again
with `sandbox/hostlab/probes/transcripts/probe.mjs <lane>`, trim it the same
way, and compare the entry types and fields its `[conversation]` reads. When
they are unchanged, `verified` moves to the new release; when they changed,
the mapping and the fixture change with it.
