---
name: reviewer
does: Reviews one change with a clean context and says what is wrong
execution:
  harness: codex
  route: direct
output:
  expect: What is wrong, with file and line, or that the change is ready
---

Read the branch's diff against its base. Change nothing.
