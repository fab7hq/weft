# What an Eval takes in

Each example makes its work through weftd, as a person and a team would, on `dev` (weft `8602bc0`, fab7 `68f110e`).
It then opens the Eval a person can open on it. Claude Code's stand-in and HostLab's scripted judges stand in for the
models. HostLab's `e2e/baseline/scope.mjs` made them; `manifest.json` records its digests.

For each example, `manifest.json` holds:

- `observed`: what RingFrame froze when the Eval opened. That is the Asks it covers, its Git span and commits, the
  files it reads and the prompts it saw unrecorded.
- `contract`: what the review unit requires: the result, its intent, evidence and gaps.
- `verdict`: how the two differ.

Each example's `ledger.jsonl` is kept beside it.

| Example | Verdict | Why |
| --- | --- | --- |
| selected-reply | widened | The Eval took a later, unrelated Ask's commit as the reply's change |
| corrected-request | held | Both Asks, the correction linked as a follow-up |
| two-goals-one-session | held | Each goal has its own Ask and commit; the first ends at the next Ask's base, not a pinned revision |
| one-change-across-panes | widened | The other pane's file is judged under the first pane's request |
| team-strategy-one-worker | varies | Every step's text is a request; the Eval ends at the live working tree |
| team-strategy-two-workers | held across workers | The same Asks, commits and file as one worker |
| team-strategy-one-retry | widened | The failed attempt and its retry are requests |
| reply-without-request | refused / widened | Weft refuses (`no_unit`); `ringframe eval open` with no Ask named takes every open Ask |
| fresh-reply-then-correction | widened | The reply's Eval took its later follow-up and that follow-up's change |
| fresh-panes-separate-commits | held | Only because the commits came in order |
| fresh-strategy-new-file | held in files, varies in intent | The dropped approach's file stays, as it does in the result |

The three `team-strategy-*` examples make one deliverable. The contract gives them one scope: one result, the same
intent and constraints. Today's scope changes with retries, not with worker count. The prompts it counts as
unrecorded (the lead's mail turns) vary from run to run.

## Refined once, on the fresh examples

1. A selected result ends at its own revision. A later Ask, follow-up or correction amends later results only.
2. The end is the selected result's revision, never the next Ask's base.
3. A strategy change does not shrink a deliverable: what earlier steps left in it stays in scope.

## The legacy example

The Ask, Eval and Seal of shipped v0.8.5 are in `../state/v0.8.5/settled/state.tar.gz`, named in `manifest.json`.
They are read as recorded and never scoped again.
