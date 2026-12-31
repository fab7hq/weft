//! Who is connected, and what each is told.

use super::*;

/// What an act is on: a work, its words, an Eval.
pub(super) struct On<'a> {
    pub(super) text: Option<&'a str>,
    pub(super) eval: Option<&'a str>,
    /// What the person chose in a Seal's dialog.
    pub(super) draft: Option<&'a weft_core::ask::Draft>,
}

/// Send a line to a client: false when it has gone or stopped reading. Then
/// nothing more is written to it, and it reads the end of what it was sent,
/// so it knows it was let go. What it wrote is still read: a signal's
/// connection closes as soon as it has written.
pub(super) fn deliver(s: &mut UnixStream, wire: &[u8]) -> bool {
    let sent = weft_proto::send(s, wire).is_ok();
    if !sent {
        let _ = s.shutdown(std::net::Shutdown::Write);
    }
    sent
}

/// A newer Weft, and where its program is.
#[derive(Clone)]
pub(super) struct Newer {
    pub(super) version: String,
    pub(super) program: PathBuf,
}

#[derive(Default)]
pub(super) struct Clients {
    pub(super) next: u64,
    pub(super) sinks: HashMap<u64, UnixStream>,
    /// Which project each client attached to. A client that has not attached
    /// yet is in none, and hears nothing.
    pub(super) watching: HashMap<u64, usize>,
    /// Clients whose open is not answered yet: they hear nothing of their
    /// project until the answer, which holds everything as it is then.
    pub(super) opening: std::collections::HashSet<u64>,
    /// The size each window opened its project at, then the size it last
    /// drew a terminal at: the size a sign-in it asks for starts at.
    pub(super) sizes: HashMap<u64, (u16, u16)>,
    /// Clients that opened their project with `output: "none"`: they are
    /// never sent a pane's raw bytes (remote.md D4).
    pub(super) quiet: std::collections::HashSet<u64>,
    /// What each client called itself in its hello.
    pub(super) names: HashMap<u64, String>,
    /// When `presence` was last sent.
    pub(super) presence: Option<std::time::Instant>,
    /// `weft remote`'s last view, and the client that published it, which
    /// is where acts for it go (remote.md D8).
    pub(super) remote: Option<(u64, serde_json::Value)>,
}

impl Clients {
    pub(super) fn add(&mut self, stream: UnixStream) -> u64 {
        let id = self.next;
        self.next += 1;
        self.sinks.insert(id, stream);
        id
    }

    /// Send to everyone watching this project. A client that has gone is
    /// simply dropped — its departure is not an error, it is how a client
    /// leaves.
    pub(super) fn broadcast(&mut self, project: usize, event: &Out) {
        let wire = Line::Event(event.clone()).encode();
        let (watching, opening) = (&self.watching, &self.opening);
        self.sinks.retain(|id, s| {
            watching.get(id) != Some(&project) || opening.contains(id) || deliver(s, &wire)
        });
    }

    /// Send to every client, whatever project it watches, or none.
    pub(super) fn broadcast_all(&mut self, event: &Out) {
        let wire = Line::Event(event.clone()).encode();
        self.sinks.retain(|_, s| deliver(s, &wire));
    }

    pub(super) fn named(&self, client: u64, name: &str) -> bool {
        self.names.get(&client).is_some_and(|n| n.starts_with(name))
    }

    /// The person typed into Weft here: say so, at most once in ten seconds.
    /// Only the app's typing counts; a remote device's is not the person at
    /// the machine (remote.md D6).
    pub(super) fn typed(&mut self, client: u64) {
        if !self.named(client, "weft-desktop")
            || self.presence.is_some_and(|at| at.elapsed() < PRESENCE_EVERY)
        {
            return;
        }
        self.presence = Some(std::time::Instant::now());
        self.broadcast_all(&Out::Presence { at: crate::turns::now_millis() });
    }

    /// A pane's bytes, to everyone watching this project who asked for them.
    pub(super) fn broadcast_output(&mut self, project: usize, pane: u32, seq: u64, bytes: Vec<u8>) {
        let wire = Line::Event(Out::Output { pane, seq, bytes }).encode();
        let (watching, quiet, opening) = (&self.watching, &self.quiet, &self.opening);
        self.sinks.retain(|id, s| {
            watching.get(id) != Some(&project)
                || quiet.contains(id)
                || opening.contains(id)
                || deliver(s, &wire)
        });
    }

    /// A job, to whoever has to show it: a project's to that project's
    /// clients, the machine's to every client. The client whose call began
    /// it is sent it with that call.
    pub(super) fn send_job(&mut self, send: jobs::Send) {
        let wire = Line::Event(Out::Progress { job: send.job.clone() }).encode();
        let asker = send.call.map(|(client, call)| {
            let job = weft_proto::Job { call: Some(call), ..send.job.clone() };
            (client, Line::Event(Out::Progress { job }).encode())
        });
        let (watching, opening) = (&self.watching, &self.opening);
        self.sinks.retain(|id, s| {
            if let Some((client, own)) = &asker
                && client == id
            {
                return deliver(s, own);
            }
            let hears =
                send.project.is_none_or(|p| watching.get(id) == Some(&p) && !opening.contains(id));
            !hears || deliver(s, &wire)
        });
    }

    pub(super) fn send_to(&mut self, id: u64, line: &Line) {
        let wire = line.encode();
        if let Some(s) = self.sinks.get_mut(&id)
            && !deliver(s, &wire)
        {
            self.sinks.remove(&id);
        }
    }
}

/// Who is shown the RingFrame view: a project's clients, or the one client
/// that asked with no project open.
#[derive(Clone, Copy)]
pub(super) enum Viewer {
    Project(usize),
    Client(u64),
}
