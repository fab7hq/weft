---
name: software-delivery
does: Takes issues from a board to a reviewed change in DEV
on:
  - watch: tools/board
    every: 10m
defaults:
  harness: claude-code
limits:
  steps_per_item: 6
steps:
  - builder
  - agent: reviewer
    back: builder
---

Keep delivery moving: the issues on the board, shipped to DEV. A second model reviews each change.
Nothing goes beyond DEV: I take it from there.
