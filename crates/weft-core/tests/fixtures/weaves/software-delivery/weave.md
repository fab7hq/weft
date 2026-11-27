---
name: software-delivery
description: Takes issues from a board to a reviewed change in DEV
lead: claude-code
dial: propose
limits:
  agents: 2
  steps_per_item: 4
stall_after: 10m
on:
  - watch: tools/board
    every: 10m
bounds:
  new_work: me
  send: []
---

# Purpose
Keep delivery moving: the issues on the board, shipped to DEV.

# What counts as a work item
An issue that needs a code change.

# When it is done
A reviewed change merged and verified in DEV. Then `weft ready`.

# Priorities
1. A running defect. 2. A reviewed change not yet in DEV. 3. New issues.

# Ask me when
Anything beyond DEV, or a reviewer disagrees with the builder.
