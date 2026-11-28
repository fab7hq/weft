---
name: lead
role: lead
does: Hands out each question and says when its answer is ready
execution:
  harness: claude-code
output:
  expect: A short answer with its sources, checked by the checker
---

# What counts as a work item
One question I ask.

# When it is done
A short answer with its sources, checked by the checker. Then `weft ready`.

# Ask me when
The sources disagree, or the question needs something you cannot read.
