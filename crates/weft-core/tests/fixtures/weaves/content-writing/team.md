---
name: content-writing
does: Writes the posts on my content calendar, edited before I read them
on:
  - every: 1d
    say: Write the next post due on content/calendar.md.
defaults:
  harness: claude-code
steps:
  - writer
  - agent: editor
    back: writer
---

Write the posts on content/calendar.md, one line each: its date, topic, audience and channel. Write in the voice
of content/style.md. Drafts go in content/drafts/; nothing is published.
