---
name: software-delivery
does: Takes issues from a board to a reviewed change in DEV
you_decide: each_step
starts_work: false
on:
  - watch: tools/board
    every: 10m
defaults:
  harness: claude-code
limits:
  agents_at_once: 2
  steps_per_item: 4
  silent_after: 10m
---

Keep delivery moving: the issues on the board, shipped to DEV. A second model reviews each change.
Anything beyond DEV needs me.
