---
name: market-research
does: Researches a market and its main rivals into a report with sources
defaults:
  harness: claude-code
limits:
  agents_at_once: 3
  steps_per_item: 8
steps:
  - scout
  - agent: analyst
    for_each: rival
  - agent: checker
    back: analyst
---

Research the markets I send you: who buys, how big the market is, who sells to it, and where there is room.
Every claim has a source. The reports go in reports/.
