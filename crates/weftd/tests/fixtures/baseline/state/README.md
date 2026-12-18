# Project state, as two builds leave it

One scenario, run the same way on two builds, each in a home of its own, with a stand-in for Claude Code. The
stand-in sends Claude Code's own hooks through `weft signal` and calls no model. The Eval judges are HostLab's
scripted judge.

| Build | weft | fab7 |
| --- | --- | --- |
| `v0.8.5` | tag `v0.8.5` (`4c2cb55`) | tag `v0.8.3` (`e62d5f7`) |
| `dev` | `8602bc0` (reports 0.8.5) | `68f110e` |

The scenario and its stand-in are HostLab's `e2e/baseline/` (`run.mjs`, `lab.mjs`, `claude.mjs`). Each `made.json`
records the script's and the binary's digests.

## What is in a state

In one Git workspace, in order:

1. An Ask, its change, an Eval with two scripted judges, and a Seal answering "not sure" to each question.
2. A follow-up Ask, its change, and an Eval left without a Seal.
3. An Ask left open.
4. The pane team `panes`: its lead asks its helper a step, the helper reports, and the person stops the team.
5. The native team `native`: its lead spawns its native agent `finder`, which reports.
6. The team `active`, still at work: its helper's report is queued in the lead's mail while the lead's turn goes on.

`active/` is copied while the `active` team works. `settled/` is copied after every team is stopped and weftd is
shut down: a team at work stops on the second Stop, as it does for the person.

Each folder holds:

- `state.tar.gz`: the workspace (`ws/`, with `.git`), the home's `.fab7` (`home/.fab7`, without Sense's model) and
  the stand-in's transcripts (`home/.claude`). Records name their first paths, `/tmp/baseline/<build>/ws` and
  `/tmp/baseline/<build>/home`; extract the archive there to open it as it was.
- `board.json`: what weftd last said of the Asks (`units`), the panes (`agents`) and each team (`weaves`).
- `files.json`: every file's sha256, workspace and home apart.

## Reopened by the same build

`reopen.json`: the build started again on the settled state, compared with what it said before it shut down.

| | Asks | Teams | Files that changed |
| --- | --- | --- | --- |
| `v0.8.5` | same | same | `.fab7/weft/panes.json`: its pane, whose program ended with weftd, is dropped |
| `dev` | same | same | the same |

## Where the builds differ

- **A native step's proof.** v0.8.5's `weft ask` answers with the step's whole prompt, and the subagent's spawn
  carries it, so RingFrame records an `ask.submission` and the board shows the Ask `Arrived` (exact). On `dev`,
  the answer is one line naming the file the step's words are in. The step is proven by its spawn and by the ids
  its subagent's hooks give (the step keeps its `child`), so the board shows the Ask `TakenByAgent`, and the
  ledger has no `ask.submission` for it.
- **The lead's prompt.** The two builds word the native agents' paragraph differently.
