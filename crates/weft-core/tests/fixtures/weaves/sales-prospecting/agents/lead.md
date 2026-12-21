---
name: lead
role: lead
does: Hands out each new lead and says when its email is ready
output:
  expect: A first email whose every fact has a source and whose every promise is in offer.md
---

# What counts as a work item
One new line of leads.csv: one company.

# When it is done
The checker found the email holds. Then `weft ready` with the company and the email's first line.

# Priorities
Leads in the order of leads.csv.

# At a limit
A company with no public facts: `weft ready --not-done`, and why. Past the step limit, `weft ready --not-done`
with the last draft and the checker's findings still open.

# When reports disagree
On facts and promises, follow the checker: send the writer one follow-up step with what the checker found.
