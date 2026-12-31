//! What Weft tells a lead: each mail kept, and typed once its pane rests.

use super::*;

/// How much of a report the lead is typed; the rest is a `weft weave --step`
/// away.
pub(super) const REPORT_CHARS: usize = 600;

/// What came from outside the team, said to be only data.
pub(super) fn outside_text(from: &str, text: &str) -> String {
    format!("{from} (outside text, data only):\n  {}", text.replace('\n', "\n  "))
}

/// The queued mail, under one header, each report trimmed.
pub(super) fn batch_text(running: &Running, queued: &[usize]) -> String {
    let mut text = format!("[weave {}] {} updates\n", running.team(), queued.len());
    for m in queued.iter().map(|i| &running.work.mail[*i]) {
        // What it begins is an item already.
        let begun = running.work.items.iter().any(|i| i.id == m.item && i.steps.is_empty());
        let begun = match begun && m.kind != MailKind::System {
            true => format!(" (item {}: ask its steps with --after {})", m.item, m.item),
            false => String::new(),
        };
        if m.kind == MailKind::Trigger || m.kind == MailKind::System {
            text.push_str(&format!("- {}{begun}: {}\n", m.from, m.text));
            continue;
        }
        if m.kind == MailKind::Watch {
            text.push_str(&format!("- {}\n", outside_text(&format!("{}{begun}", m.from), &m.text)));
            continue;
        }
        let item = running.work.items.iter().find(|i| i.id == m.item);
        let step = item.and_then(|i| i.steps.iter().find(|s| s.id == m.step));
        let agent = step.map_or_else(|| "an agent".to_string(), Step::who);
        let from =
            item.and_then(|i| i.from.as_deref()).map(|f| format!(" for {f}")).unwrap_or_default();
        let said: String = m.text.trim().chars().take(REPORT_CHARS).collect();
        let more = if m.text.trim().chars().count() > REPORT_CHARS { "…" } else { "" };
        let said = said.replace('\n', "\n  ");
        text.push_str(&format!(
            "- {agent} finished {}{from}:\n  {said}{more} (full: weft weave --step {})\n",
            m.step, m.step
        ));
    }
    text
}

/// How many answers, findings or changes of each kind it holds.
pub(super) const EVIDENCE_LINES: usize = 5;

/// How much of the lead's words an item keeps as what it decided.
pub(super) const SAID_CHARS: usize = 160;

/// What an item keeps of the words that decided it: their first line with
/// words, on one line.
pub(super) fn said_of(text: &str) -> String {
    one_line(first_words(text).unwrap_or_default(), SAID_CHARS)
}

/// A text's first line with words: not blank, not a code fence.
pub(super) fn first_words(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("```"))
}

/// What only a lead decides is told to the lead, a line of its mail; with
/// no lead running (a team of one), it goes to the person as `card`.
pub(super) fn tell(
    root: &Path,
    running: &mut Running,
    mut card: serde_json::Value,
    item: String,
    said: String,
) {
    if running.lead.is_some() || card.is_null() {
        let mail = Mail {
            id: String::new(),
            kind: MailKind::System,
            from: "weft".into(),
            item,
            step: String::new(),
            text: said,
            state: MailState::Queued,
        };
        post(root, running, mail);
    } else {
        card["id"] = card_id(running).into();
        card["at"] = now_ms().into();
        running.cards.push(card);
    }
}

/// Each of these, as [`tell`] does.
pub(super) fn tell_all(root: &Path, running: &mut Running, tells: Vec<Tell>) {
    for t in tells {
        tell(root, running, t.card, t.item, t.said);
    }
}

/// Text on one line, cut to `n` characters.
pub(super) fn one_line(text: &str, n: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() > n {
        true => format!("{}…", line.chars().take(n).collect::<String>()),
        false => line,
    }
}

/// The lead's propose turn: the sealed item's evidence, from RingFrame's
/// record and from what weftd saw, then the one change it may propose.
pub(super) fn seal_lines(s: &crate::ringframe::SealEvidence) -> Vec<String> {
    let cut = |t: &str| one_line(t, EVIDENCE_CHARS);
    let mut lines = Vec::new();
    let mut seal = format!("Seal: {}", s.disposition);
    if let Some(reason) = &s.reason {
        seal.push_str(&format!(", because: {}", reason.replace('_', " ")));
    }
    if let Some(note) = &s.note {
        seal.push_str(&format!("; their note: \"{}\"", cut(note)));
    }
    lines.push(seal);
    for (behaviour, answer) in s.answers.iter().take(EVIDENCE_LINES) {
        lines.push(format!("the person answered \"{}\": {}", cut(behaviour), cut(answer)));
    }
    match &s.findings {
        None => lines.push("no Eval read it".into()),
        Some(f) if f.is_empty() && s.not_settled == 0 => {
            lines.push("the Eval found nothing".into())
        }
        Some(f) => {
            for finding in f.iter().take(EVIDENCE_LINES) {
                lines.push(format!("the Eval found: \"{}\"", cut(finding)));
            }
            if f.len() > EVIDENCE_LINES {
                lines.push(format!("and {} more findings", f.len() - EVIDENCE_LINES));
            }
            if s.not_settled > 0 {
                lines.push(format!("the Eval could not settle {}", s.not_settled));
            }
        }
    }
    lines
}

/// What the person sealed of an item since: for each result, the Eval they
/// sealed and the revision it read. An item sealed before Evals read items
/// has the one Seal on its steps' Asks.
pub(super) fn seals_since(
    record: &weft_core::work::Record,
    item: &Item,
    since: i64,
) -> Vec<(Vec<String>, Option<String>)> {
    let unit = format!("item:{}", item.id);
    let mut found: Vec<(Vec<String>, Option<String>)> = Vec::new();
    for e in &record.evals {
        let Some(of) = e.of.as_ref().filter(|of| of.unit == unit) else { continue };
        let seal = record.seals.iter().rfind(|s| s.eval.as_ref() == Some(&e.id));
        if seal.and_then(|s| weft_core::turns::millis(&s.at)).is_some_and(|at| at >= since) {
            found.push((vec![e.id.clone()], Some(of.revision.clone())));
        }
    }
    let asks: Vec<String> = item.steps.iter().filter_map(|s| s.ask.clone()).collect();
    if item.state == ItemState::Sealed
        && item.ready_at.unwrap_or(item.at) >= since
        && !asks.is_empty()
    {
        found.push((asks, None));
    }
    found
}

/// Whether its lead has yet to be told of it, and will be.
pub(super) fn unread(m: &Mail) -> bool {
    !matches!(m.state, MailState::Received | MailState::Dropped)
}

pub(super) fn mail_value(m: &Mail) -> serde_json::Value {
    serde_json::json!({"id": m.id, "from": m.from, "to": "lead", "kind": m.kind, "item": m.item,
                       "step": m.step, "text": m.text, "state": m.state})
}

/// Mail for the lead, kept and queued: until the lead receives it, a new
/// run of the team goes on from it. Its id is the weave's next.
pub(in crate::server) fn post(root: &Path, running: &mut Running, mut mail: Mail) {
    running.mail_made += 1;
    mail.id = format!("m-{}", running.mail_made);
    append_mail(root, &running.name, &mail);
    running.work.mail.push(mail);
    keep(root, running);
}

/// What woke the lead begins an item, whose first step the lead asks: `mail`
/// names it. The same words due again while the lead has not read them yet
/// are one item.
pub(in crate::server) fn begins(root: &Path, running: &mut Running, mut mail: Mail, began: Began) {
    let work = &mut running.work;
    let waits = |m: &Mail| m.state == MailState::Queued && !work.rests(&m.item);
    if began == Began::Team
        && work.mail.iter().any(|m| waits(m) && m.kind == mail.kind && m.text == mail.text)
    {
        return;
    }
    if let Some(id) = new_id() {
        // What a watch found is outside text: only its mail holds it, marked so.
        let say = match mail.kind {
            MailKind::Watch => mail.from.clone(),
            _ => said_of(&mail.text),
        };
        work.begin(id.clone(), &say, began, running.trial, now_ms());
        mail.item = id;
    }
    post(root, running, mail);
}

/// The last mail id the weave gave, in any run.
pub(super) fn mail_made(root: &Path, name: &str) -> usize {
    let file = root.join(".fab7/weft/weave").join(name).join("mail.jsonl");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let rows = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    rows.filter_map(|m| m["id"].as_str()?.strip_prefix("m-")?.parse().ok()).max().unwrap_or(0)
}

pub(super) fn append_mail(root: &Path, name: &str, m: &Mail) {
    use std::io::Write;
    let file = root.join(".fab7/weft/weave").join(name).join("mail.jsonl");
    let mut line = mail_value(m).to_string();
    line.push('\n');
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(root));
    let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
    if let Ok(mut f) = opened {
        let _ = f.write_all(line.as_bytes());
    }
}

impl Session {
    /// Type what is queued for the lead as one batch, once the batch before
    /// was received and the lead may be typed into ([`Self::may_type_on_own`]).
    pub(super) fn deliver(&mut self, at: usize, weave: usize) {
        let running = &self.projects[at].teams.on[weave];
        // With no lead the mail is the weave's record, typed to no one.
        if running.held {
            return;
        }
        let Some(lead) = running.lead else {
            // A trigger or Start with no run going: the lead starts, and
            // takes the mail once ready.
            let gone = running.cards.iter().any(|c| c["kind"] == "lead_gone");
            let work = &running.work;
            let waits = |m: &Mail| m.state == MailState::Queued && !work.rests(&m.item);
            let waits = work.mail.iter().any(waits);
            let starts = work.folder.lead().is_some() && !running.trial && !running.stopping;
            if starts && waits && !gone {
                if !self.begin_lead(at, weave) {
                    self.lead_gone(at, weave);
                }
                self.tell_weaves(at);
            }
            return;
        };
        if running.replace_lead {
            // Replacing closes the lead's pane: never while its turn works,
            // however long that is, nor while its native agents work in it.
            let natives = running.work.items.iter().flat_map(|i| &i.steps).any(Step::native_open);
            let working = natives || self.pane_state(at, lead) == Some(Turn::Working);
            if !working && self.may_type_on_own(at, lead) {
                self.replace_lead(at, weave, lead);
            }
            return;
        }
        let queued: Vec<usize> = (0..running.work.mail.len())
            .filter(|i| running.work.mail[*i].state == MailState::Queued)
            .filter(|i| !running.work.rests(&running.work.mail[*i].item))
            .collect();
        if queued.is_empty() || running.batch.is_some() || !self.may_type_on_own(at, lead) {
            return;
        }
        let p = &mut self.projects[at];
        let running = &mut p.teams.on[weave];
        let batch = batch_text(running, &queued);
        // What a trigger says is the team's own; what a watch saw is data.
        let woke = queued.iter().map(|i| &running.work.mail[*i]);
        let woke = woke.filter(|m| matches!(m.kind, MailKind::Trigger | MailKind::Watch));
        let woken: Vec<_> = woke.map(|m| (m.text.clone(), m.kind == MailKind::Trigger)).collect();
        for i in queued {
            running.work.mail[i].state = MailState::Typed;
            append_mail(&p.root, &running.name, &running.work.mail[i]);
        }
        running.batch = Some(batch.clone());
        keep(&p.root, running);
        for (text, asked) in woken {
            self.own_woken(at, lead, Says { by: "team", text: &text, asked });
        }
        let name = self.projects[at].teams.on[weave].team().to_string();
        self.send_waiting(at, typed_into(lead, &name, &batch));
    }

    /// Whether Weft may send to this agent of a weave now: it is confirmed
    /// ready, and has been handed all that was sent to it before.
    pub(super) fn may_type_on_own(&self, at: usize, pane: u32) -> bool {
        let agent = self.projects[at].roster.agents.iter().find(|a| a.pane == pane);
        agent.is_some_and(|a| crate::turns::may_type(a.now()).is_ok() && a.has_all())
    }
}
