---
name: software-delivery
does: Takes issues from a board to a reviewed change in DEV
on:
  - watch: tools/board
    every: 10m
defaults:
  harness: claude-code
limits:
  agents_at_once: 2
  steps_per_item: 4
  silent_after: 10m
steps:
  - builder
  - agent: reviewer
    back: builder
---

Keep delivery moving: the issues on the board, shipped to DEV. A second model reviews each change.
Nothing goes beyond DEV: I take it from there.
