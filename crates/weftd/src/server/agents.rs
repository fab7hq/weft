//! The agents: the session index, the hooks and streams that move it, and
//! what each session runs.

use super::*;
use ringframe::api::Titled;

/// The agents of a project, what is known of each, and what clients were told
/// of them.
pub(super) struct Roster {
    /// Each numbered as its pane.
    pub agents: Vec<super::headless::Agent>,
    /// The id the next agent started here is given.
    pub next_pane: u32,
    /// Each session's first prompt, as RingFrame titles it: what names an
    /// agent no Ask has titled.
    pub first_prompts: Firsts,
    /// Each agent's state, from its hooks' receipts; the session index built
    /// from them; and what clients were last told of both.
    pub turns: crate::turns::Turns,
    pub index: Index,
    pub told: Told,
    /// When ended sessions were last archived here.
    pub archived: Option<std::time::Instant>,
    /// Harness processes a receipt named and that have since gone: one
    /// gone with its start time never comes back, so it is not asked again.
    pub gone: std::collections::HashSet<(u32, String)>,
    /// The files each ended session's conversation pointed at, by its key,
    /// as it was read: a device may open these.
    pub past_files: std::collections::HashMap<String, std::collections::HashSet<PathBuf>>,
}

impl Roster {
    pub(super) fn new(turns: crate::turns::Turns) -> Self {
        Roster {
            agents: Vec::new(),
            next_pane: 0,
            first_prompts: Default::default(),
            turns,
            index: Default::default(),
            told: Default::default(),
            archived: None,
            gone: Default::default(),
            past_files: Default::default(),
        }
    }
}

/// A project's session index as last built, and what it was built from.
#[derive(Default)]
pub(super) struct Index {
    rows: Vec<weft_core::sessions::Row>,
    /// Counts the times the rows came out different.
    version: u64,
    built: Option<Built>,
    /// Something it is built from moved where no count shows it: a
    /// harness's stream opened or closed on one of its sessions.
    pub(super) stale: bool,
    /// The processes its receipts name that ran when it was built: the only
    /// ones asked about until it is built again.
    live: Vec<weft_core::sessions::Process>,
}

impl Index {
    /// Whether its session `id` of `harness` runs, as it was built.
    pub(super) fn runs(&self, harness: &str, id: &str) -> bool {
        let running = weft_core::sessions::State::Running;
        self.rows.iter().any(|r| r.harness == harness && r.id == id && r.state == running)
    }

    /// Whether its session `id` of `harness` may go on: its app can resume
    /// it, or a pane holds it.
    pub(super) fn goes_on(&self, harness: &str, id: &str) -> bool {
        self.rows
            .iter()
            .any(|r| r.harness == harness && r.id == id && (r.resumable || r.pane.is_some()))
    }
}

/// What a project's clients were last told of its agents.
#[derive(Default)]
pub(super) struct Told {
    /// Anything was told.
    told: bool,
    /// The index's version the rows were picked at.
    version: u64,
    /// The sessions carried as they are (the running and the newest ended),
    /// and how many earlier ones there are.
    pub(super) shown: Vec<weft_core::sessions::Row>,
    pub(super) earlier: usize,
}

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// What an index was built from.
#[derive(PartialEq)]
struct Built {
    turns: u64,
    gone: usize,
    judged: usize,
    /// The team sessions kept, and the panes running teams hold.
    teamed: (usize, Vec<u32>),
    ledger: u64,
    firsts: u64,
    /// Each agent, and whether it judges.
    agents: Vec<(crate::turns::Started, bool)>,
}

/// When a file last changed, and its length.
type Stamp = Option<(std::time::SystemTime, u64)>;

/// Reads what names a session no Ask has titled: its first prompt, as
/// RingFrame kept it, or as the harness's own record has it.
#[derive(Default)]
pub(super) struct FirstPrompts {
    kept: ringframe::api::FirstPrompts,
    /// Each record read: how it stood then, and the title it gave.
    records: HashMap<String, (Stamp, Option<Titled>)>,
}

impl FirstPrompts {
    fn of(
        &mut self,
        root: &Path,
        (harnesses, accounts): (&weft_core::harness::Harnesses, &crate::accounts::Kept),
        sessions: &[(String, String)],
    ) -> std::collections::BTreeMap<String, Titled> {
        let kept = ringframe::api::workspace(root).map(|ws| self.kept.of(&ws, sessions));
        let mut titles = kept.unwrap_or_default();
        let mut records = std::mem::take(&mut self.records);
        for (harness, id) in sessions.iter().filter(|(_, id)| !id.is_empty()) {
            if titles.contains_key(id) {
                continue;
            }
            let (was, title) = records.remove(id).unwrap_or_default();
            // A first prompt stays the first.
            let (now, title) = match title {
                Some(title) => (was, Some(title)),
                None => {
                    let h = harnesses.find(harness).map(|h| accounts.session(h, id));
                    Self::recorded(h.as_ref(), id, was)
                }
            };
            titles.extend(title.clone().map(|t| (id.clone(), t)));
            self.records.insert(id.clone(), (now, title));
        }
        titles
    }

    /// A session's title by its harness's own record, when it changed since
    /// `was`.
    fn recorded(
        h: Option<&weft_core::harness::Harness>,
        id: &str,
        was: Stamp,
    ) -> (Stamp, Option<Titled>) {
        let Some((h, c)) = h.and_then(|h| Some((h, h.conversation.as_ref()?))) else {
            return (None, None);
        };
        let Some(path) =
            crate::conversation::file(c, &crate::harness::OnThisMachine::config_home(h), id)
        else {
            return (None, None);
        };
        let now = std::fs::metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if now == was {
            return (was, None);
        }
        (now, crate::conversation::first_said(c, &path, ringframe::api::title_of))
    }
}

/// A project's first prompts, as last read.
pub(super) struct Firsts {
    titles: std::collections::BTreeMap<String, Titled>,
    /// Counts the times they changed.
    moves: u64,
    /// Its reader, here between reads and away during one.
    reader: Option<FirstPrompts>,
    asked: Option<std::time::Instant>,
}

impl Default for Firsts {
    fn default() -> Self {
        Firsts {
            titles: Default::default(),
            moves: 0,
            reader: Some(Default::default()),
            asked: None,
        }
    }
}

impl Firsts {
    /// What a session is called: its first prompt, shortened.
    pub(super) fn title(&self, session: &str) -> Option<String> {
        self.titles.get(session).map(|t| t.title.clone())
    }
}

impl Session {
    /// Read the first prompts of the sessions listed here and of those
    /// reviewed, which History names after they are gone, at
    /// most every few seconds and never while it is still reading: a prompt
    /// typed now names its agent soon enough. It reads off the run loop, as
    /// a read can block (a system prompt over the folder), and nothing here
    /// waits for it.
    pub(super) fn read_first_prompts(&mut self, at: usize) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(5);
        let p = &mut self.projects[at];
        if p.roster.first_prompts.asked.is_some_and(|asked| asked.elapsed() < EVERY) {
            return;
        }
        let Some(mut reader) = p.roster.first_prompts.reader.take() else { return };
        p.roster.first_prompts.asked = Some(std::time::Instant::now());
        let record = p.ledger.record();
        let reviewed = record.evals.iter().filter_map(|e| e.of.as_ref()?.unit.split_once(':'));
        let reviewed = reviewed.flat_map(|(_, id)| self.own.sessions_of(id).cloned());
        let listed: Vec<(String, String)> = p
            .roster
            .index
            .rows
            .iter()
            .filter(|r| weft_core::sessions::is_id(&r.id))
            .map(|r| (r.harness.clone(), r.id.clone()))
            .chain(reviewed)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let (tx, root, harnesses) = (self.tx.clone(), p.root.clone(), p.known.harnesses.clone());
        let accounts = self.accounts.clone();
        std::thread::spawn(move || {
            let titles = reader.of(&root, (&harnesses, &accounts), &listed);
            let _ = tx.send(Wake::FirstPrompts { project: at, reader, titles });
        });
    }

    /// What was read of a project's first prompts: kept, and told when
    /// it changed a title.
    pub(super) fn first_prompts_read(
        &mut self,
        at: usize,
        reader: FirstPrompts,
        titles: std::collections::BTreeMap<String, Titled>,
    ) {
        let Some(p) = self.projects.get_mut(at).filter(|p| !p.closed) else { return };
        let firsts = &mut p.roster.first_prompts;
        firsts.reader = Some(reader);
        if firsts.titles != titles {
            firsts.titles = titles;
            firsts.moves += 1;
            self.tell_agents(at);
        }
    }

    /// The project's session index, from Weft's own receipts, its agents
    /// and the record. An agent's session is the one it runs; a
    /// session no pane holds runs while the process its receipts name does,
    /// or while its harness's open stream says a turn runs.
    ///
    /// Only the processes of sessions not known ended are asked about each
    /// time. The index is built again only when what it is built from moved:
    /// a receipt, a process found gone, a pane, the record, a stream, a
    /// first prompt.
    fn index_now(&mut self, at: usize) {
        self.note_team_sessions(at);
        let p = &mut self.projects[at];
        for proc in &p.roster.index.live {
            let key = (proc.pid, proc.start.clone());
            if !p.roster.gone.contains(&key) && !crate::process::alive(proc) {
                p.roster.gone.insert(key);
            }
        }
        let from = |p: &Project| Built {
            turns: p.roster.turns.moves(),
            gone: p.roster.gone.len(),
            judged: p.evals.judged.len(),
            teamed: (p.teams.sessions.len(), super::weave::team_panes(p)),
            ledger: p.ledger.moves(),
            firsts: p.roster.first_prompts.moves,
            agents: p.held().collect(),
        };
        let now = from(p);
        if !p.roster.index.stale && p.roster.index.built.as_ref() == Some(&now) {
            return;
        }
        let mut heard = p.roster.turns.heard();
        let mut live = Vec::new();
        for h in &mut heard {
            let Some(proc) = h.process.as_ref() else { continue };
            // A process gone with its start time never comes back.
            let key = (proc.pid, proc.start.clone());
            if p.roster.gone.contains(&key) {
                continue;
            }
            if !crate::process::alive(proc) {
                p.roster.gone.insert(key);
                continue;
            }
            live.push(proc.clone());
            // A harness's shared server holds every session, so it is no
            // session's process, however old the receipt that names it.
            let server =
                p.known.harnesses.find(&h.session.harness).map(|f| f.server_args.as_slice());
            if crate::process::is_server(proc, server.unwrap_or(&[])) {
                h.process = None;
            }
        }
        let streamed = &self.heard.streamed;
        let p = &mut self.projects[at];
        // A judge's session is no agent of the person's.
        let theirs: Vec<_> = heard
            .into_iter()
            .filter(|h| !p.evals.judged.contains(&h.session.id))
            .map(|h| {
                let key = (h.session.harness.clone(), h.session.id.clone());
                weft_core::sessions::Heard { streamed: streamed.contains(&key), ..h }
            })
            .collect();
        let agents: Vec<_> = p.held().filter(|(_, judge)| !judge).map(|(map, _)| map).collect();
        let gone = &p.roster.gone;
        let alive =
            |proc: &weft_core::sessions::Process| !gone.contains(&(proc.pid, proc.start.clone()));
        let mut rows = weft_core::sessions::index(&theirs, &agents, &p.ledger.units(), &alive);
        // A team's session is its team's: reached from the team, not AGENTS,
        // once no running team holds its pane.
        let held = super::weave::team_panes(p);
        rows.retain(|r| {
            !p.teams.sessions.contains(&r.id) || r.pane.is_some_and(|n| held.contains(&n))
        });
        let all = &self.accounts.all;
        // Until its app names its session, only the agent knows its account.
        let agents = &p.roster.agents;
        let account = |r: &weft_core::sessions::Row| {
            let holds = agents.iter().find(|a| Some(a.pane) == r.pane);
            holds.map_or(all.session(&r.id), |a| a.account.as_str())
        };
        rows.retain(|r| !all.removed(&r.harness, account(r)));
        for r in &mut rows {
            r.account = all.shown(&r.harness, account(r));
        }
        let firsts = &p.roster.first_prompts.titles;
        weft_core::sessions::first_prompt_titles(&mut rows, |id| {
            firsts.get(id).map(|t| (t.title.clone(), t.whole.clone()))
        });
        let built = Some(from(p));
        let index = &mut p.roster.index;
        if rows != index.rows {
            index.rows = rows;
            index.version += 1;
        }
        (index.live, index.stale, index.built) = (live, false, built);
    }

    /// Tell a project's clients what moved: the sessions carried as they are
    /// that changed, came or went. The rows are picked again only when the
    /// index moved.
    pub(super) fn tell_agents(&mut self, at: usize) {
        use weft_core::sessions::{Row, carried};
        self.index_now(at);
        let zone = crate::turns::zone();
        let p = &mut self.projects[at];
        let told = &mut p.roster.told;
        let (version, first, was_earlier) = (p.roster.index.version, !told.told, told.earlier);
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        if first || told.version != version {
            let shown = carried(&p.roster.index.rows);
            let was: HashMap<String, &Row> = told.shown.iter().map(|r| (r.key(), r)).collect();
            changed = shown.iter().filter(|r| was.get(&r.key()) != Some(r)).cloned().collect();
            let keys: std::collections::HashSet<String> = shown.iter().map(Row::key).collect();
            gone = told.shown.iter().map(Row::key).filter(|k| !keys.contains(k)).collect();
            told.earlier = p.roster.index.rows.len() - shown.len();
            (told.shown, told.version) = (shown, version);
        }
        let still = changed.is_empty() && gone.is_empty() && told.earlier == was_earlier;
        if !first && still {
            return;
        }
        told.told = true;
        let earlier = told.earlier;
        self.clients.broadcast(at, &Out::Agents { changed, gone, earlier, zone });
    }

    /// `read` `what: "sessions"`: the sessions past those carried as they
    /// are, newest first, a page at a time after the row `after` names;
    /// with `q`, only those a search for it finds, among them all.
    pub(super) fn earlier_sessions(
        &mut self,
        at: usize,
        after: Option<&str>,
        q: Option<&str>,
    ) -> Answer {
        let p = &self.projects[at];
        let shown: std::collections::HashSet<String> =
            p.roster.told.shown.iter().map(|r| r.key()).collect();
        let q = q.map(str::trim).filter(|q| !q.is_empty());
        let found: Vec<&weft_core::sessions::Row> = p
            .roster
            .index
            .rows
            .iter()
            .filter(|r| !shown.contains(&r.key()))
            .filter(|r| q.is_none_or(|q| weft_core::sessions::matches(r, q)))
            .collect();
        let start = match after {
            Some(a) => found.iter().position(|r| r.key() == a).map_or(found.len(), |i| i + 1),
            None => 0,
        };
        let end = (start + weft_core::sessions::PAGE).min(found.len());
        let next = (end < found.len()).then(|| found[end - 1].key());
        Answer::Ok(serde_json::json!({
            "rows": &found[start..end],
            "total": found.len(),
            "next": next,
        }))
    }

    /// Archive this project's ended sessions when it opens, and once a day
    /// after.
    pub(super) fn archive_when_due(&mut self, at: usize) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
        let p = &mut self.projects[at];
        if p.closed || p.roster.archived.is_some_and(|a| a.elapsed() < EVERY) {
            return;
        }
        p.roster.archived = Some(std::time::Instant::now());
        let keep = crate::routing::read_at(&self.config, &p.known.harnesses).keep_days();
        let archive = self.config.with_file_name("archive").join("sessions");
        self.archive(at, keep, &archive, crate::turns::now_millis());
    }

    /// Move to `archive` the receipts of every session here that has not run
    /// for `keep` days and belongs to no work still to be sealed, and stop
    /// listing them. They can be moved back by hand. RingFrame's own files
    /// in the project are not touched; 0 days keeps every session.
    fn archive(&mut self, at: usize, keep: u64, archive: &Path, now: i64) {
        if keep == 0 {
            return;
        }
        self.index_now(at);
        let p = &mut self.projects[at];
        // The sessions any unsealed work was asked in, or arrived in.
        let units = p.ledger.units();
        let work = weft_core::work::work(&units, &p.ledger.record());
        let mut working = std::collections::HashSet::new();
        for u in work.units.iter().filter(|u| !u.sealed()) {
            for ask in units.iter().filter(|a| u.asks.contains(&a.ask_id)) {
                working.extend(ask.session_ref.clone());
                working.extend(ask.arrived.as_ref().map(|a| a.session.clone()));
            }
        }
        let before = now - keep as i64 * DAY_MILLIS;
        let dir = p.roster.turns.dir().to_path_buf();
        let Some(key) = dir.file_name() else { return };
        let mut moved = Vec::new();
        for r in &p.roster.index.rows {
            let old = r.state != weft_core::sessions::State::Running && r.last < before;
            if !old || !weft_core::sessions::is_id(&r.id) || working.contains(&r.id) {
                continue;
            }
            let file = format!("{}.jsonl", r.id);
            let (from, to) = (dir.join(&r.harness).join(&file), archive.join(key).join(&r.harness));
            if std::fs::create_dir_all(&to).is_ok()
                && std::fs::rename(&from, to.join(&file)).is_ok()
            {
                moved.push(from);
            }
        }
        for harness in moved.iter().filter_map(|f| f.parent()) {
            let _ = std::fs::remove_dir(harness);
        }
        p.roster.turns.forget(&moved);
    }

    /// One agent's state, read now.
    pub(super) fn pane_state(&self, at: usize, pane: u32) -> Option<Turn> {
        self.projects[at].roster.agents.iter().find(|a| a.pane == pane)?.now()
    }

    /// One hook, as `weft signal` sent it. An event
    /// naming an agent counts only with that agent's token. One naming none
    /// is a session no agent of Weft's holds, in the project its workspace is in. Accepted, it is
    /// recorded in Weft's receipts; anything else is dropped unrecorded.
    pub(super) fn signal(&mut self, mut sent: weft_core::signal::Sent) {
        // A session or harness that is not only an id names no file and is
        // passed to no one: both become paths and arguments.
        use weft_core::sessions::is_id;
        if !is_id(&sent.session) || !is_id(&sent.harness) {
            return;
        }
        // Its harness's own stream gives this session's turn; a subagent's
        // own hook, in the same session, is its own turn's.
        if sent.child.is_none()
            && self.heard.streamed.contains(&(sent.harness.clone(), sent.session.clone()))
        {
            sent.state = None;
        }
        once(&mut self.heard.forwarded, &mut sent);
        if let Some(pane) = sent.pane {
            let token = sent.token.as_deref().unwrap_or_default();
            let Some(at) = self.projects.iter().position(|p| {
                !p.closed && !token.is_empty() && p.roster.agents.iter().any(|a| a.is(pane, token))
            }) else {
                return;
            };
            self.agent_signalled(at, pane, &sent);
            let root = self.projects[at].root.clone();
            self.write_receipt(&root, &sent);
            self.tell_agents(at);
            self.team_signalled(at, pane, sent);
            return;
        }
        // A session stays in the project it was first heard in: its app's
        // working folder moves with each command it runs.
        let key = (sent.harness.clone(), sent.session.clone());
        let root = match self.heard.homes.get(&key) {
            Some(root) => root.clone(),
            None => {
                let home = crate::receipts::home(&self.receipts, &sent.harness, &sent.session);
                let Some(root) = home.or_else(|| project_of(sent.workspace.as_deref()?)) else {
                    return;
                };
                self.heard.homes.insert(key, root.clone());
                root
            }
        };
        // An open project is keyed by the path it was opened at.
        let at = self
            .projects
            .iter()
            .position(|p| !p.closed && p.root.canonicalize().is_ok_and(|r| r == root));
        let root = at.map_or(root, |at| self.projects[at].root.clone());
        // A sub-agent's own hook: how its native agent's step stands.
        if matches!(sent.forward.as_deref(), Some("native_child" | "native_said")) {
            if let Some(at) = at {
                self.native_heard(at, &sent);
            }
            return;
        }
        if let Some(at) = at {
            self.listen(at, &sent.harness);
        }
        sent.said = None;
        self.write_receipt(&root, &sent);
        // A shared server's open stream speaks of every session it holds,
        // this one too, even if its turn began before the stream opened.
        if let Some(at) = at.filter(|_| sent.shared && self.heard.streams.contains(&sent.harness))
            && self.heard.streamed.insert((sent.harness.clone(), sent.session.clone()))
        {
            self.projects[at].roster.index.stale = true;
        }
        if let Some(at) = at {
            self.tell_agents(at);
        }
        // The lead's follow-up to, or stop of, a subagent it started.
        if let Some(at) = at
            && self.native_aimed(at, &sent)
        {
            (sent.forward, sent.prompt) = (None, None);
        }
        self.heard.forwarders.send(&root, sent);
    }
}

impl Session {
    /// Record a signal in Weft's receipts and, when it added a line, in the
    /// turns of the open project it belongs to. weftd writes every receipt,
    /// so this is how the turns follow them without reading the folder.
    pub(super) fn write_receipt(&mut self, root: &Path, sent: &weft_core::signal::Sent) {
        let now = crate::turns::now_millis();
        if !matches!(crate::receipts::record(&self.receipts, root, sent, now), Ok(true)) {
            return;
        }
        let dir = crate::receipts::project_dir(&self.receipts, root);
        for p in self.projects.iter_mut().filter(|p| !p.closed && p.roster.turns.dir() == dir) {
            p.roster.turns.reread(&sent.harness, &sent.session);
        }
    }

    /// Open a harness's own stream, once, when its harness file names one
    /// and its server's socket is there; with none, hooks alone apply. It is
    /// opened again on the next hook after its server closes it,
    /// never on a timer.
    pub(super) fn listen(&mut self, at: usize, harness: &str) {
        use crate::harness::OnThisMachine;
        if self.heard.streams.contains(harness) {
            return;
        }
        let Some(h) = self.projects.get(at).and_then(|p| p.known.harnesses.find(harness)) else {
            return;
        };
        let Some(listen) = h.listen.clone() else { return };
        let socket = h.config_home().join(&listen.socket);
        if !socket.exists() {
            return;
        }
        self.heard.streams.insert(harness.to_string());
        let (tx, harness) = (self.tx.clone(), harness.to_string());
        std::thread::spawn(move || {
            eprintln!("weft: listening to {harness}'s stream at {}", socket.display());
            let ended = crate::listen::run(&socket, &listen, |heard| {
                let _ = tx.send(Wake::Heard { harness: harness.clone(), heard });
            });
            match ended {
                Ok(()) => eprintln!("weft: {harness}'s stream closed"),
                Err(e) => eprintln!("weft: {harness}'s stream ended: {e}"),
            }
            let _ = tx.send(Wake::Unheard { harness });
        });
    }

    /// A session's turn as its harness's stream said it, recorded as a hook's
    /// would be, in the open project whose receipts already hold the session.
    /// The stream names no workspace, so a session no hook tied to a project
    /// is no one's.
    pub(super) fn heard(&mut self, harness: String, heard: weft_core::listen::Heard) {
        let weft_core::listen::Heard { session, state, outcome, .. } = heard;
        if !weft_core::sessions::is_id(&harness) || !weft_core::sessions::is_id(&session) {
            return;
        }
        let file = |root: &Path| {
            crate::receipts::project_dir(&self.receipts, root)
                .join(&harness)
                .join(format!("{session}.jsonl"))
        };
        let known = self.projects.iter().position(|p| !p.closed && file(&p.root).exists());
        let Some(at) = known else { return };
        if self.heard.streamed.insert((harness.clone(), session.clone())) {
            self.projects[at].roster.index.stale = true;
        }
        let root = self.projects[at].root.clone();
        let sent = weft_core::signal::Sent {
            harness,
            session,
            state: Some(state),
            outcome,
            ..Default::default()
        };
        self.write_receipt(&root, &sent);
        self.tell_agents(at);
    }
}

/// 128 random bits, as hex, or none when the system gives none: a pane is
/// never started with a token anyone could guess.
pub(super) fn new_token() -> Option<String> {
    use std::io::Read as _;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The project a workspace path is in, as RingFrame resolves a workspace: the
/// nearest folder at or above it that holds a record (`.fab7/rf/`), looking
/// no higher than its Git repository, else the path itself. A
/// path that is not an absolute folder is none. `~/.fab7/` alone, which
/// every machine with Weft has, makes no project.
fn project_of(path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return None;
    }
    let path = path.canonicalize().ok().filter(|p| p.is_dir())?;
    for dir in path.ancestors() {
        if dir.join(".fab7").join("rf").is_dir() {
            return Some(dir.to_path_buf());
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    Some(path)
}

/// A read of a conversation, and whom to answer: of a pane, or of the session
/// this row's key names.
#[derive(Clone)]
pub(super) struct Reading {
    pub call: (u64, u64),
    pub pane: Option<u32>,
    pub unit: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

type Files = std::collections::HashSet<PathBuf>;
type Talks<'a> = (&'a str, Option<&'a str>, &'a mut Files);

impl Session {
    /// An agent's harness, its session, and the files its conversation
    /// pointed at.
    fn talks(&mut self, at: usize, pane: u32) -> Option<Talks<'_>> {
        let a = self.projects[at].roster.agents.iter_mut().find(|a| a.pane == pane)?;
        Some((&a.harness, a.session.as_deref(), &mut a.files))
    }

    /// `read conversation`: a pane's, or with none a session's. `asks`: where
    /// its harness is to say which words are thinking, the answer comes later.
    pub(super) fn conversation_read(&mut self, at: usize, to: Reading, asks: bool) -> Answer {
        let Reading { pane, unit, before, after, .. } = to.clone();
        let newest = before.is_none() && after.is_none();
        if asks
            && newest
            && let Some(of) = self.conversation_session(at, pane, &unit)
        {
            self.read_anew(&of);
        }
        let (read, unknown) = match pane {
            Some(pane) => self.conversation(at, pane, before, after),
            None => self.session_conversation(at, &unit, before, after),
        };
        // In its own terminal, its harness tells nobody else.
        if !asks || !unknown || self.in_terminal(at, pane) {
            return read;
        }
        let Some(of) = self.conversation_session(at, pane, &unit) else { return read };
        self.ask_spoken(at, of, to);
        Answer::Later
    }

    fn conversation_session(
        &mut self,
        at: usize,
        pane: Option<u32>,
        key: &str,
    ) -> Option<(String, String)> {
        let Some(pane) = pane else { return self.kept_session(at, key) };
        let (harness, session, _) = self.talks(at, pane)?;
        Some((harness.to_string(), session?.to_string()))
    }

    /// The harness and the id of a session no pane holds, by its row's key.
    fn kept_session(&self, at: usize, key: &str) -> Option<(String, String)> {
        let mut rows = self.projects[at].roster.index.rows.iter();
        let row = rows.find(|r| r.key() == key && !r.id.is_empty());
        row.map(|r| (r.harness.clone(), r.id.clone())).or_else(|| self.team_step_session(at, key))
    }

    /// A pane's newest page, the page before a cursor, or what was added after
    /// one, and whether its harness is to be asked which of its words are
    /// thinking. A harness without `[conversation]`, or no file known, found
    /// or allowed, reads as unreadable, never refused.
    pub(super) fn conversation(
        &mut self,
        at: usize,
        pane: u32,
        before: Option<String>,
        after: Option<String>,
    ) -> (Answer, bool) {
        let Some((harness, session, files)) = self.talks(at, pane) else {
            return (Answer::No("no_pane", "there is no such pane here".into()), false);
        };
        let (harness, session) = (harness.to_string(), session.map(str::to_string));
        // The files its items point at, found on the disk now: a device may
        // read only these.
        let mut files = files.clone();
        let of = (harness.as_str(), session.as_deref());
        let read = self.conversation_of(at, of, (before, after), &mut files);
        if let Some((.., held)) = self.talks(at, pane) {
            *held = files;
        }
        read
    }

    /// The same of a subagent of a pane's session, by its harness's id.
    pub(super) fn child_conversation(
        &mut self,
        at: usize,
        (pane, child): (u32, &str),
        before: Option<String>,
        after: Option<String>,
    ) -> Answer {
        use crate::conversation as c;
        use weft_core::conversation::Cursor;
        let cursor = |t: Option<String>| t.map(|t| Cursor::of(&t).ok_or(())).transpose();
        let (Ok(before), Ok(after)) = (cursor(before), cursor(after)) else {
            return Answer::No("bad_request", "that cursor is not one weftd gave".into());
        };
        let project = &mut self.projects[at];
        let root = project.root.clone();
        let Some(a) = project.roster.agents.iter_mut().find(|a| a.pane == pane) else {
            return Answer::No("no_pane", "there is no such pane here".into());
        };
        let Some(told) = a.children.get(child) else {
            return Answer::Ok(c::Answer::Unreadable.json());
        };
        let mut read = match after {
            Some(after) => told.after(after),
            None => told.page(before),
        };
        if let c::Answer::Page { items, .. } | c::Answer::Grown { items, .. } = &mut read {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let base = crate::files::Base { root: &root, home: home.as_deref() };
            crate::files::refs(items, &base, &mut a.files);
        }
        Answer::Ok(read.json())
    }

    /// The same of a session no pane holds, by its row's key.
    pub(super) fn session_conversation(
        &mut self,
        at: usize,
        key: &str,
        before: Option<String>,
        after: Option<String>,
    ) -> (Answer, bool) {
        let Some((harness, id)) = self.kept_session(at, key) else {
            return (Answer::No("no_session", "there is no such session here".into()), false);
        };
        let of = (harness.as_str(), Some(id.as_str()));
        let mut files = self.projects[at].roster.past_files.remove(key).unwrap_or_default();
        let read = self.conversation_of(at, of, (before, after), &mut files);
        self.projects[at].roster.past_files.insert(key.to_string(), files);
        read
    }

    fn conversation_of(
        &self,
        at: usize,
        (harness, session): (&str, Option<&str>),
        (before, after): (Option<String>, Option<String>),
        files: &mut std::collections::HashSet<PathBuf>,
    ) -> (Answer, bool) {
        use crate::conversation as c;
        use crate::harness::OnThisMachine;
        use weft_core::conversation::Cursor;
        use weft_core::steps::Said;
        let cursor = |t: Option<String>| t.map(|t| Cursor::of(&t).ok_or(())).transpose();
        let (Ok(before), Ok(after)) = (cursor(before), cursor(after)) else {
            return (Answer::No("bad_request", "that cursor is not one weftd gave".into()), false);
        };
        let p = &self.projects[at];
        let h = match session {
            Some(session) => self.app_of(at, harness, session),
            None => p.known.harnesses.find(harness).cloned(),
        };
        let h = h.as_ref();
        let Some((h, mapping)) = h.and_then(|h| Some((h, h.conversation.as_ref()?))) else {
            return (Answer::Ok(c::Answer::Unreadable.json()), false);
        };
        let path = session.and_then(|s| c::file(mapping, &h.config_home(), s));
        let mut read = match after {
            Some(after) => c::after(mapping, path.as_deref(), after),
            None => c::page(mapping, path.as_deref(), before),
        };
        let mut unknown = false;
        if let c::Answer::Page { items, .. } | c::Answer::Grown { items, .. } = &mut read {
            unknown = session.is_some_and(|s| self.plain(h, s, items));
            let of = session.map(|s| (harness.to_string(), s.to_string()));
            let stepped = of.as_ref().map(|of| self.own.stepped(of)).unwrap_or_default();
            Said::tell(items, stepped);
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let base = crate::files::Base { root: &p.root, home: home.as_deref() };
            crate::files::refs(items, &base, files);
        }
        (Answer::Ok(read.json()), unknown)
    }

    /// Where a file the pane's conversation pointed at (`unit`) is, or one
    /// of the team the pane makes or changes; with no pane, one an ended
    /// `session`'s pointed at, or with neither one of a team's files.
    pub(super) fn file_located(
        &mut self,
        at: usize,
        (pane, session): (Option<u32>, Option<&str>),
        unit: &str,
    ) -> Answer {
        let root = self.projects[at].root.clone();
        let files = match (pane, session) {
            (None, None) => self.team_files(at).into_iter().collect(),
            (None, Some(key)) => {
                // Read here by an earlier daemon: its newest page again.
                if !self.projects[at].roster.past_files.contains_key(key)
                    && let (no @ Answer::No(..), _) = self.session_conversation(at, key, None, None)
                {
                    return no;
                }
                self.projects[at].roster.past_files.get(key).cloned().unwrap_or_default()
            }
            (Some(n), _) => {
                let team = self.making_files(at, n);
                let Some((.., files)) = self.talks(at, n) else {
                    return Answer::No("no_pane", "there is no such pane here".into());
                };
                let mut files = files.clone();
                files.extend(team);
                files
            }
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let base = crate::files::Base { root: &root, home: home.as_deref() };
        match crate::files::located(&base, &files, unit) {
            Some(v) => Answer::Ok(v),
            None => Answer::No("no_file", "that file is not one this agent pointed at".into()),
        }
    }
}

/// A line of a file is forwarded once per session: a later hook that finds
/// the same newest line has received nothing new, and a record of the
/// submission already forwarded is not one again.
fn once(forwarded: &mut std::collections::HashSet<String>, sent: &mut weft_core::signal::Sent) {
    let mut first = |key: Option<String>| {
        key.is_none_or(|key| forwarded.insert(format!("{}\0{}\0{key}", sent.harness, sent.session)))
    };
    if !first(sent.prompt_key.take()) {
        sent.prompt = None;
        sent.also.clear();
    }
    sent.also.retain_mut(|r| first(r.key.take()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use weft_core::signal::{Received, Sent};

    #[test]
    fn a_line_is_forwarded_once_as_the_prompt_or_as_another_record() {
        let mut forwarded = std::collections::HashSet::new();
        let line = |key: &str| Received { text: "ship it".into(), key: Some(key.into()) };
        let hook = |also: Vec<Received>| Sent {
            harness: "claude-code".into(),
            session: "s1".into(),
            prompt: Some("Set: ship it".into()),
            also,
            ..Sent::default()
        };
        let mut sent = hook(vec![line("/r:9")]);
        once(&mut forwarded, &mut sent);
        assert_eq!(sent.also.len(), 1, "first seen");
        let mut sent = hook(vec![line("/r:9"), line("/r:20")]);
        once(&mut forwarded, &mut sent);
        assert_eq!(sent.prompt.as_deref(), Some("Set: ship it"), "the hook's own text is no line");
        assert_eq!(
            sent.also,
            [Received { text: "ship it".into(), key: None }],
            "only the new line"
        );
        let mut sent =
            Sent { prompt_key: Some("/r:20".into()), also: vec![line("/r:31")], ..hook(vec![]) };
        once(&mut forwarded, &mut sent);
        assert_eq!(
            (sent.prompt, sent.also.len()),
            (None, 0),
            "a line forwarded already, and nothing after it"
        );
        let mut sent = hook(vec![line("/r:31")]);
        once(&mut forwarded, &mut sent);
        assert_eq!(sent.also.len(), 1, "a line not forwarded with nothing is still new");
    }
}

/// The session index, its pages, its archive and first prompts, in a daemon
/// of their own.
#[cfg(test)]
mod index_tests {
    use std::time::{Duration, Instant};

    use weft_core::sessions::{Row, State};

    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    /// A daemon of its own, with one project in it, and the project's
    /// sessions as its answers and events have told them.
    struct Daemon {
        dir: tempfile::TempDir,
        root: PathBuf,
        receipts: PathBuf,
        writer: UnixStream,
        reader: Lines<UnixStream>,
        next: u64,
        rows: Vec<Row>,
        earlier: usize,
    }

    impl Daemon {
        fn start() -> Self {
            Self::with_config("")
        }

        fn with_config(config: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let weft_dir = dir.path().join("weft");
            let root = dir.path().join("proj");
            std::fs::create_dir_all(&weft_dir).unwrap();
            std::fs::create_dir_all(&root).unwrap();
            let root = root.canonicalize().unwrap();
            let (sock, cfg) = (weft_dir.join("weft.sock"), weft_dir.join("config.toml"));
            std::fs::write(&cfg, config).unwrap();
            let world = crate::outside::Fixed::new()
                .with_release(Err("no release in this world".into()))
                .shared();
            let harnesses = weft_core::harness::fixture::harnesses();
            let (sock_srv, cfg_srv) = (sock.clone(), cfg.clone());
            std::thread::spawn(move || {
                let _ = Session::serve_in(&sock_srv, &cfg_srv, Some(harnesses), world);
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !weft_proto::is_live(&sock) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let stream = UnixStream::connect(&sock).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut daemon = Daemon {
                dir,
                root,
                receipts: crate::receipts::base_of(&cfg),
                reader: Lines::new(stream.try_clone().unwrap()),
                writer: stream,
                next: 1,
                rows: Vec::new(),
                earlier: 0,
            };
            daemon.call(Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
            daemon
        }

        /// A call's answer, or its refusal's code.
        fn call(&mut self, call: Call) -> Result<serde_json::Value, String> {
            self.call_seeing(call).0
        }

        /// A call's answer, and the events that came before it, each taken.
        fn call_seeing(&mut self, call: Call) -> (Result<serde_json::Value, String>, Vec<Out>) {
            let id = self.next;
            self.next += 1;
            weft_proto::send(&mut self.writer, &Line::Call { id, call }.encode()).unwrap();
            let mut events = Vec::new();
            loop {
                match self.reader.next() {
                    Ok(Some(Line::Result { id: got, result })) if got == id => {
                        return (Ok(result), events);
                    }
                    Ok(Some(Line::Error { id: got, code, .. })) if got == id => {
                        return (Err(code), events);
                    }
                    Ok(Some(Line::Event(ev))) => {
                        self.take(&ev);
                        events.push(ev);
                    }
                    Ok(Some(_)) => {}
                    other => panic!("no answer to call {id}: {other:?}"),
                }
            }
        }

        fn take(&mut self, ev: &Out) {
            if let Out::Agents { changed, gone, earlier, .. } = ev {
                weft_core::sessions::apply(&mut self.rows, changed, gone);
                self.earlier = *earlier;
            }
        }

        /// The project's sessions carried as they are, as opening it answers
        /// them.
        fn open(&mut self) -> Vec<Row> {
            let path = self.root.display().to_string();
            let opened = self.call(Call::Open { path, rows: 24, cols: 80, raw: false }).unwrap();
            self.rows = serde_json::from_value(opened["agents"]["sessions"].clone()).unwrap();
            self.earlier = opened["agents"]["earlier"].as_u64().unwrap() as usize;
            self.rows.clone()
        }

        /// One page of the earlier sessions.
        fn page(&mut self, after: Option<&str>, q: Option<&str>) -> serde_json::Value {
            self.call(Call::Read {
                what: "sessions".into(),
                unit: String::new(),
                pane: None,
                before: None,
                after: after.map(str::to_string),
                q: q.map(str::to_string),
            })
            .unwrap()
        }

        /// Wait until the sessions, as told, hold.
        fn told(&mut self, within: Duration, holds: impl Fn(&[Row]) -> bool) -> bool {
            let until = Instant::now() + within;
            while Instant::now() < until {
                if holds(&self.rows) {
                    return true;
                }
                if let Ok(Some(Line::Event(ev))) = self.reader.next() {
                    self.take(&ev);
                }
            }
            holds(&self.rows)
        }

        /// A session in which something was said, and its latest event.
        fn receipt(&self, session: &str, state: &str, at: i64, pid: Option<(u32, String)>) {
            if state == "ended" {
                self.receipt(session, "working", at - 1, None);
            }
            let sent = weft_core::signal::Sent {
                harness: "claude-code".into(),
                session: session.into(),
                state: Some(state.into()),
                pid: pid.as_ref().map(|p| p.0),
                pid_start: pid.map(|p| p.1),
                ..Default::default()
            };
            assert!(crate::receipts::record(&self.receipts, &self.root, &sent, at).unwrap());
        }

        fn signal(&mut self, sent: weft_core::signal::Sent) {
            let line = Line::Event(Out::Signal(Box::new(sent))).encode();
            weft_proto::send(&mut self.writer, &line).unwrap();
        }

        fn receipt_file(&self, session: &str) -> PathBuf {
            crate::receipts::project_dir(&self.receipts, &self.root)
                .join(format!("claude-code/{session}.jsonl"))
        }

        fn archived_file(&self, session: &str) -> PathBuf {
            let key = weft_core::sessions::project_key(&self.root);
            self.dir.path().join(format!("weft/archive/sessions/{key}/claude-code/{session}.jsonl"))
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            let _ = weft_proto::send(
                &mut self.writer,
                &Line::Call { id: u64::MAX, call: Call::Shutdown }.encode(),
            );
        }
    }

    fn row<'a>(rows: &'a [Row], id: &str) -> Option<&'a Row> {
        rows.iter().find(|r| r.id == id)
    }

    fn now() -> i64 {
        crate::turns::now_millis()
    }

    #[test]
    fn an_ended_sessions_receipt_is_read_when_the_project_opens_and_not_on_a_tick() {
        let mut d = Daemon::start();
        d.receipt("s-old", "ended", now(), None);
        let rows = d.open();
        assert_eq!(row(&rows, "s-old").map(|r| r.state), Some(State::Ended));
        // Changed behind weftd's back: no tick reads the folder, so it stays
        // as weftd last read it.
        d.receipt("s-old", "working", now(), None);
        std::thread::sleep(Duration::from_millis(1_000));
        let rows = d.open();
        let old = row(&rows, "s-old").unwrap();
        assert_eq!((old.state, old.turn), (State::Ended, None), "{rows:?}");
    }

    #[test]
    fn a_receipt_weftd_writes_moves_its_session_at_once() {
        let mut d = Daemon::start();
        assert!(d.open().is_empty());
        d.signal(weft_core::signal::Sent {
            harness: "claude-code".into(),
            session: "s-new".into(),
            state: Some("working".into()),
            workspace: Some(d.root.display().to_string()),
            ..Default::default()
        });
        // The signal comes before the call on the same connection, so the
        // daemon has told it by the time it answers: no tick in between.
        let (_, events) = d.call_seeing(Call::Hello { client: "test".into(), protocol: PROTOCOL });
        let told = events.iter().any(|e| {
            matches!(e, Out::Agents { changed, .. }
                if row(changed, "s-new").is_some_and(|r| r.turn == Some(Turn::Working)))
        });
        assert!(told, "{events:?}");
    }

    /// A session started in another folder stays that folder's when a
    /// command it runs moves its app into this project.
    #[test]
    fn a_session_first_heard_elsewhere_never_joins_this_project() {
        let mut d = Daemon::start();
        let away = tempfile::tempdir().unwrap();
        let hook = |session: &str, state: &str, workspace: &Path| weft_core::signal::Sent {
            harness: "claude-code".into(),
            session: session.into(),
            state: Some(state.into()),
            workspace: Some(workspace.display().to_string()),
            ..Default::default()
        };
        d.signal(hook("s-away", "working", away.path()));
        d.signal(hook("s-away", "turn_ended", &d.root.clone()));
        d.signal(hook("s-here", "working", &d.root.clone()));
        let rows = d.open();
        assert!(row(&rows, "s-here").is_some(), "{rows:?}");
        assert!(row(&rows, "s-away").is_none(), "{rows:?}");
    }

    #[test]
    fn a_process_found_gone_ends_its_session() {
        let mut d = Daemon::start();
        let mut child = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let start = crate::process::info(child.id()).unwrap().start;
        d.receipt("s-run", "working", now(), Some((child.id(), start)));
        let rows = d.open();
        assert_eq!(row(&rows, "s-run").map(|r| r.state), Some(State::Running), "{rows:?}");
        child.kill().unwrap();
        child.wait().unwrap();
        let ended = d.told(Duration::from_secs(3), |rows| {
            row(rows, "s-run").is_some_and(|r| r.state == State::Ended)
        });
        assert!(ended, "a tick asks the live process, finds it gone, and ends its session");
    }

    #[test]
    fn a_session_another_program_runs_is_not_started_again() {
        let mut d = Daemon::start();
        let mut child = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let start = crate::process::info(child.id()).unwrap().start;
        d.receipt("s-run", "working", now(), Some((child.id(), start)));
        assert_eq!(row(&d.open(), "s-run").map(|r| r.state), Some(State::Running));
        let again = Call::StartSession {
            harness: "claude-code".into(),
            session: Some("s-run".into()),
            folder: None,
            account: None,
        };
        assert_eq!(d.call(again), Err("running".into()), "one writer per session");
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// A first prompt whose read blocks (a FIFO stands for a system prompt
    /// over the folder) holds no call: the daemon answers meanwhile, and the
    /// title comes once the read does.
    #[test]
    fn a_first_prompt_read_that_blocks_holds_no_call() {
        use std::os::unix::fs::OpenOptionsExt;
        let mut d = Daemon::start();
        d.receipt("s-slow", "turn_ended", now(), None);
        let folder = d.root.join(".fab7/rf/sessions/claude-code/s-slow");
        std::fs::create_dir_all(&folder).unwrap();
        let fifo = folder.join("prompts.jsonl");
        let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a valid, NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(row(&d.open(), "s-slow").is_some());
        // Ticks go by: the read starts and blocks on the FIFO.
        std::thread::sleep(Duration::from_millis(600));
        for _ in 0..5 {
            let asked = Instant::now();
            d.call(Call::Hello { client: "test".into(), protocol: PROTOCOL }).unwrap();
            assert!(asked.elapsed() < Duration::from_secs(1), "answered while the read waits");
        }
        // A reader is waiting on it (opening it for writing without one fails).
        let mut w = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
            .expect("the read is under way");
        use std::io::Write as _;
        w.write_all(b"{\"text\":\"fix the flaky test\"}\n").unwrap();
        drop(w);
        let titled = d.told(Duration::from_secs(3), |rows| {
            row(rows, "s-slow").and_then(|r| r.title.as_deref()) == Some("fix the flaky test")
        });
        assert!(titled, "the title comes once the read does");
    }

    /// RingFrame keeps no prompt of a session that only its harness recorded.
    #[test]
    fn a_session_is_titled_by_its_harnesss_own_record_of_its_first_prompt() {
        let home = tempfile::tempdir().unwrap();
        // SAFETY: nextest runs each test in a process of its own.
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", home.path()) };
        let mut d = Daemon::start();
        d.receipt("s-new", "working", now(), None);
        assert_eq!(row(&d.open(), "s-new").unwrap().title, None);
        let folder = home.path().join("projects/p");
        std::fs::create_dir_all(&folder).unwrap();
        let said = |text: &str| {
            let entry = serde_json::json!({"type": "user", "promptSource": "sdk",
                "message": {"role": "user", "content": text}});
            format!("{entry}\n")
        };
        let first = [said("/clear"), said("say hi\nto everyone"), said("more")].concat();
        std::fs::write(folder.join("s-new.jsonl"), first).unwrap();
        let titled = d.told(Duration::from_secs(8), |rows| {
            row(rows, "s-new").and_then(|r| r.title.as_deref()) == Some("say hi")
        });
        assert!(titled);
    }

    #[test]
    fn a_client_of_another_protocol_is_refused() {
        let mut d = Daemon::start();
        // A client that has said no hello yet.
        d.writer = UnixStream::connect(d.dir.path().join("weft/weft.sock")).unwrap();
        d.writer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        d.reader = Lines::new(d.writer.try_clone().unwrap());
        let refused = d.call(Call::Hello { client: "old".into(), protocol: PROTOCOL - 1 });
        assert_eq!(refused, Err("protocol".into()));
        assert_eq!(PROTOCOL, 13);
        // Refused, it opens nothing and says nothing to an agent.
        let path = d.root.display().to_string();
        let opened = d.call(Call::Open { path, rows: 24, cols: 80, raw: true });
        assert_eq!(opened, Err("protocol".into()));
        let said = d.call(Call::Session { pane: 1, verb: weft_proto::SessionVerb::End });
        assert_eq!(said, Err("protocol".into()));
        d.call(Call::Hello { client: "new".into(), protocol: PROTOCOL }).unwrap();
        let path = d.root.display().to_string();
        assert!(d.call(Call::Open { path, rows: 24, cols: 80, raw: true }).is_ok());
    }

    /// A folder that is gone opens no project; one already open stays open,
    /// its agents still at work.
    #[test]
    fn a_project_whose_folder_is_gone_is_not_opened() {
        let mut d = Daemon::start();
        let open = |path: &std::path::Path| Call::Open {
            path: path.display().to_string(),
            rows: 24,
            cols: 80,
            raw: true,
        };
        let root = d.root.clone();
        assert_eq!(d.call(open(&root.join("gone"))), Err("no_folder".into()));
        d.open();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(d.call(open(&root)).is_ok());
    }

    /// What made or sent an Ask is refused by name: never a plain send, and
    /// nothing is recorded.
    #[test]
    fn an_act_that_made_an_ask_is_unsupported_and_records_nothing() {
        let mut d = Daemon::start();
        d.open();
        for act in ["ask", "follow_up", "send", "proceed"] {
            let asked = d.call(Call::Act {
                act: act.into(),
                unit: Some("ask_1".into()),
                text: Some("Fix it.".into()),
                eval: None,
                draft: None,
            });
            assert_eq!(asked, Err("unsupported".into()), "{act}");
        }
        let sheet = d.call(Call::Read {
            what: "ask".into(),
            unit: r#"{"harness":"claude-code","words":"Fix it."}"#.into(),
            pane: None,
            before: None,
            after: None,
            q: None,
        });
        assert_eq!(sheet, Err("unsupported".into()));
        let ledger = d.root.join(".fab7/rf/ledger.jsonl");
        assert!(!std::fs::read_to_string(ledger).unwrap_or_default().contains("ask."));
    }

    /// Opening carries the running and the newest ended; the earlier ones come
    /// 50 at a time, newest first, and a search finds among them all.
    #[test]
    fn earlier_sessions_come_a_page_at_a_time_and_a_search_reaches_them_all() {
        let mut d = Daemon::start();
        let yesterday = now() - 2 * DAY;
        for i in 0..120 {
            d.receipt(&format!("old-{i:03}"), "turn_ended", yesterday + i * 1000, None);
        }
        d.receipt("today-1", "turn_ended", now(), None);
        let rows = d.open();
        assert_eq!((rows.len(), d.earlier), (7, 114), "{rows:?}");
        assert_eq!((rows[1].id.as_str(), rows[6].id.as_str()), ("old-119", "old-114"), "any day");
        let first = d.page(None, None);
        assert_eq!(
            (first["total"].as_u64(), first["rows"].as_array().unwrap().len()),
            (Some(114), 50)
        );
        assert_eq!(first["rows"][0]["id"], "old-113", "newest first");
        let next = first["next"].as_str().unwrap().to_string();
        assert_eq!(next, "claude-code/old-064");
        let second = d.page(Some(&next), None);
        assert_eq!(second["rows"][0]["id"], "old-063");
        let third = d.page(second["next"].as_str(), None);
        assert_eq!(third["rows"].as_array().unwrap().len(), 14);
        assert!(third["next"].is_null(), "the last page");
        let found = d.page(None, Some(" OLD-01 "));
        let ids: Vec<_> =
            found["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(found["total"], 10, "{ids:?}");
        assert_eq!(ids.first(), Some(&"old-019"));
        assert_eq!(d.page(None, Some("today"))["total"], 0, "the newest are not earlier");
    }

    /// A day of many sessions: opening carries only the newest 7 ended ones;
    /// the rest of the day comes first among the earlier.
    #[test]
    fn a_busy_day_carries_its_newest_seven_and_pages_the_rest() {
        let mut d = Daemon::start();
        let at = now() - 60_000;
        for i in 0..45 {
            d.receipt(&format!("day-{i:02}"), "turn_ended", at + i * 100, None);
        }
        d.receipt("older", "turn_ended", now() - 2 * DAY, None);
        let rows = d.open();
        let cap = weft_core::sessions::LATEST_ENDED;
        assert_eq!((rows.len(), d.earlier), (cap, 45 - cap + 1), "{rows:?}");
        assert_eq!((rows[0].id.as_str(), rows[cap - 1].id.as_str()), ("day-44", "day-38"));
        let first = d.page(None, None);
        assert_eq!(first["total"], 39);
        assert_eq!(first["rows"][0]["id"], "day-37", "the day's older ones, then before");
        assert_eq!(first["rows"][38]["id"], "older");
    }

    #[test]
    fn an_ended_session_quiet_past_its_days_is_archived_unless_its_work_is_open() {
        let mut d = Daemon::start();
        d.receipt("eight", "ended", now() - 8 * DAY, None);
        d.receipt("six", "ended", now() - 6 * DAY, None);
        d.receipt("working", "ended", now() - 8 * DAY, None);
        let rf = d.root.join(".fab7/rf");
        std::fs::create_dir_all(rf.join("sessions/claude-code/eight")).unwrap();
        std::fs::write(rf.join("sessions/claude-code/eight/prompts.jsonl"), "{}\n").unwrap();
        let compiled = serde_json::json!({
            "schema": "ringframe.ledger/1", "event_id": "evt_1", "type": "ask.compiled",
            "time": "2026-09-19T14:02:00Z", "id": "ask_1",
            "actor": {"kind": "human", "id": "local-user"}, "links": [],
            "data": {
                "title": "still open", "selected_capability": "native_plan",
                "delivery_mode": "native_plan",
                "host": {"name": "claude-code", "profile_id": "claude-code",
                         "session_ref": "working", "session_ref_source": "capture"},
                "source": {"role": "source_intent", "path": "x", "bytes": 2, "sha256": "a"},
                "prompt": {"role": "generated_prompt", "path": "y", "bytes": 9, "sha256": "b"},
                "source_verified": "exact", "limitations": [],
                "classification": {}, "route_explanation": {}
            }
        });
        std::fs::write(rf.join("ledger.jsonl"), format!("{compiled}\n")).unwrap();
        let rows = d.open();
        assert!(!d.receipt_file("eight").exists());
        assert!(d.archived_file("eight").exists(), "moved, to be moved back by hand");
        assert!(d.receipt_file("six").exists(), "within seven days");
        assert!(d.receipt_file("working").exists(), "its work is not sealed");
        assert!(rf.join("sessions/claude-code/eight/prompts.jsonl").exists(), "RingFrame's");
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!((ids.as_slice(), d.earlier), (&["six", "working"][..], 0), "no longer listed");
    }

    #[test]
    fn zero_days_keeps_every_session() {
        let mut d = Daemon::with_config("[sessions]\nkeep_days = 0\n");
        d.receipt("old", "ended", now() - 400 * DAY, None);
        let rows = d.open();
        assert!(d.receipt_file("old").exists());
        assert_eq!((rows.len(), d.earlier), (1, 0), "still listed");
    }
}
