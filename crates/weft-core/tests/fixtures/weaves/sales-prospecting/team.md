---
name: sales-prospecting
does: Researches each new lead and drafts a first email to it
on:
  - watch: cat leads.csv
    every: 30m
defaults:
  harness: claude-code
limits:
  steps_per_item: 6
steps:
  - researcher
  - writer
  - agent: checker
    back: writer
---

Each line of leads.csv is a company, with a contact when I have one. Research it and draft a first email about
them, not about us. offer.md says what we sell and to whom. Drafts go in outreach/; nothing is sent and no one
is contacted.
