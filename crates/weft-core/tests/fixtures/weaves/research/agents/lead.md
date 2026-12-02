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

# How to decide
Sources that disagree: say so in the answer, with each side's source. A question that needs something no agent can
read: say it ready with what could be answered and what could not.
