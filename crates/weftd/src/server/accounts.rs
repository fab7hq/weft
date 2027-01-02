//! The person's accounts of each agent app: which one an agent runs as, and
//! adding, naming and removing them. All of it on this machine: what a device
//! sees of an account is its name, its email and how it stands.

use weft_core::accounts::{OWN, Refused, Who};
use weft_core::onboarding::{Account, State, View};

use super::{Answer, Session, Viewer, Wake};
use crate::harness::Harness;
use crate::onboarding::Says;

/// The apps whose own folder nobody was signed in to when last asked, and the
/// view as it was last told.
#[derive(Default)]
pub(super) struct Looks {
    empty: std::collections::BTreeSet<String>,
    seen: Option<View>,
}

impl Looks {
    pub(super) fn seen(&self) -> Option<&View> {
        self.seen.as_ref()
    }
}

/// A login that was to add an account is over: what the app said of it.
pub(super) struct Added {
    pub app: Harness,
    pub id: String,
    pub name: String,
    pub said: (Option<bool>, Option<Who>),
    pub asked: (u64, u64),
}

fn refused(why: Refused) -> Answer {
    match why {
        Refused::Name => Answer::No("account_name", "an account's name is a few words".into()),
        Refused::Taken => Answer::No("account_taken", "another account has that name".into()),
    }
}

fn gone() -> Answer {
    Answer::No("no_account", "that account is not in Weft".into())
}

impl Session {
    /// `harness` as its account of this id, as this project runs it.
    pub(super) fn app_as(&self, at: usize, harness: &str, account: &str) -> Option<Harness> {
        let h = self.projects[at].known.harnesses.find(harness)?;
        Some(self.accounts.run(h, account))
    }

    /// `harness` as the account this session of it is in.
    pub(super) fn app_of(&self, at: usize, harness: &str, session: &str) -> Option<Harness> {
        self.app_as(at, harness, self.accounts.all.session(session))
    }

    /// The account an agent starts as: the one its session is in, else the
    /// one `asked` for, else the one used last in the project.
    pub(super) fn account_for(
        &self,
        at: usize,
        h: &Harness,
        session: Option<&str>,
        asked: Option<&str>,
    ) -> Result<String, Answer> {
        if !h.has_accounts() {
            return Ok(OWN.into());
        }
        let all = &self.accounts.all;
        let root = self.projects[at].root.to_string_lossy();
        let id = match session.map(|s| all.session(s)).or(asked) {
            Some(id) => all.find(&h.name, id).map(|a| a.id),
            None => all.pick(&root, &h.name),
        };
        id.ok_or_else(gone)
    }

    /// The account a reader of this unit takes of `harness`: that of the work
    /// it reads, when the same app did it.
    pub(super) fn account_of_unit(&self, harness: &str, unit: &str) -> Option<String> {
        let id = unit.split_once(':').map_or(unit, |(_, id)| id);
        let of = |(app, _): &&(String, String)| app == harness;
        let (_, session) = self.own.sessions_of(id).find(of)?;
        let account = self.accounts.all.session(session);
        self.accounts.all.find(harness, account).map(|a| a.id)
    }

    /// The account that would read this unit in `harness`.
    pub(super) fn reads_as(&self, at: usize, harness: &str, unit: &str) -> String {
        let root = self.projects[at].root.to_string_lossy();
        let of = self.account_of_unit(harness, unit);
        of.or_else(|| self.accounts.all.pick(&root, harness)).unwrap_or_else(|| OWN.into())
    }

    /// Which account an agent's session is in, kept for when it is gone on with.
    pub(super) fn account_has(&mut self, at: usize, pane: u32) {
        let agents = &self.projects[at].roster.agents;
        let Some(a) = agents.iter().find(|a| a.pane == pane) else { return };
        let Some(session) = a.who().1 else { return };
        if self.accounts.all.session(&session) != a.account {
            let id = a.account.clone();
            self.accounts.change(|all| all.has_session(&session, &id));
        }
    }

    /// The person started an agent as this account here.
    pub(super) fn account_used(&mut self, at: usize, pane: u32) {
        let p = &self.projects[at];
        let root = p.root.to_string_lossy().into_owned();
        let Some(a) = p.roster.agents.iter().find(|a| a.pane == pane) else { return };
        let (app, id) = (a.who().0, a.account.clone());
        if p.known.harnesses.find(&app).is_some_and(Harness::has_accounts) {
            let before = self.accounts.all.pick(&root, &app);
            self.accounts.change(|all| all.used(&root, &app, &id));
            if before.as_ref() != Some(&id) {
                self.accounts_moved();
            }
        }
    }

    /// Who the apps say is signed in to each account.
    pub(super) fn accounts_said(&mut self, says: Vec<Says>) {
        let before = self.accounts.all.clone();
        for (app, id, is, who) in says {
            if id == OWN && is.is_some() {
                match is {
                    Some(false) => self.looks.empty.insert(app.clone()),
                    _ => self.looks.empty.remove(&app),
                };
            }
            if is == Some(true) {
                self.accounts.change(|all| all.signed_in(&app, &id, who.as_ref()));
            }
        }
        if self.accounts.all != before {
            self.accounts_moved();
        }
    }

    /// The view with the accounts used last, as it is told; and kept, for what
    /// changes with no app asked again.
    pub(super) fn setup_told(&mut self, view: serde_json::Value) -> serde_json::Value {
        let Ok(mut seen) = serde_json::from_value::<View>(view.clone()) else { return view };
        seen.last.clone_from(self.accounts.all.last());
        self.limits.fill(&mut seen);
        let told = serde_json::to_value(&seen).unwrap_or(view);
        self.looks.seen = Some(seen);
        told
    }

    /// A new account of `harness` called `name`: its id and the app as it.
    pub(super) fn new_account(
        &self,
        h: &Harness,
        name: &str,
    ) -> Result<(String, String, Harness), Answer> {
        if !h.has_accounts() {
            return Err(Answer::No("one_account", format!("{} has one account", h.title)));
        }
        let name = self.accounts.all.name(&h.name, "", name).map_err(refused)?;
        // The app's own folder, when nobody ever signed in to it: the app
        // outside Weft is signed in then too, as it would be without Weft.
        let empty = self.accounts.all.own_unknown(&h.name) && self.looks.empty.contains(&h.name);
        let id = match empty {
            true => OWN.to_string(),
            false => {
                let token = super::agents::new_token();
                let none = || Answer::No("sign_in", "the system gave no randomness".into());
                token.map(|t| t[..12].to_string()).ok_or_else(none)?
            }
        };
        self.accounts.make(h, &id).map_err(|e| Answer::No("sign_in", e.to_string()))?;
        Ok((id.clone(), name, self.accounts.run(h, &id)))
    }

    /// The login of a new account is over. Nobody signed in: it is no account.
    /// Someone whose account Weft knows: that one is back, and this one goes.
    pub(super) fn account_added(&mut self, did: Added) {
        let Added { app, id, name, said: (is, who), asked: (client, call_id) } = did;
        let joined = (is == Some(true)).then(|| {
            let who = who.unwrap_or_default();
            self.accounts.change(|all| all.joined(&app.name, &id, &name, who))
        });
        if joined.as_ref() != Some(&id) {
            let (out, kept) = (self.outside.clone(), self.accounts.clone());
            let signed_in = joined.is_some();
            let (app, id) = (app, id);
            std::thread::spawn(move || {
                if signed_in {
                    out.sign_out(&app);
                }
                kept.drop_unused(&app, &id);
            });
        }
        let answer = match &joined {
            Some(id) => Answer::Ok(serde_json::json!({"account": id})),
            None => Answer::nothing(),
        };
        let _ = self.tx.send(Wake::Answer { client, call_id, answer });
        if joined.is_some() {
            self.accounts_moved();
        }
        self.look_again(client);
        self.ask_models(true);
    }

    pub(super) fn look_again(&mut self, client: u64) {
        let to = self.project_of(client).map_or(Viewer::Client(client), Viewer::Project);
        self.setup(to, ("look", "", "", ""), None);
    }

    pub(super) fn rename_account(&mut self, app: &str, id: &str, name: &str) -> Answer {
        let name = match self.accounts.all.name(app, id, name) {
            Ok(name) => name,
            Err(why) => return refused(why),
        };
        if !self.accounts.change(|all| all.rename(app, id, &name)) {
            return gone();
        }
        self.accounts_moved();
        Answer::nothing()
    }

    /// Take an account out of Weft, with its sessions. Not while one works.
    pub(super) fn remove_account(&mut self, app: &str, id: &str) -> Answer {
        let mut theirs = Vec::new();
        for (at, p) in self.projects.iter().enumerate().filter(|(_, p)| !p.closed) {
            let known = p.known.harnesses.find(app).is_some_and(Harness::has_accounts);
            for a in p.roster.agents.iter().filter(|a| known && a.runs_as(app, id)) {
                if let Some(code) = a.busy() {
                    return Answer::No(code, "an agent of this account works".into());
                }
                theirs.push((at, a.pane));
            }
        }
        if !self.accounts.change(|all| all.remove(app, id)) {
            return gone();
        }
        for (at, pane) in theirs {
            self.close_agent(at, pane);
        }
        self.accounts_moved();
        Answer::nothing()
    }

    /// Something of the accounts changed: every client is told how they
    /// stand, and what each agent and session is called.
    fn accounts_moved(&mut self) {
        if let Some(mut view) = self.looks.seen.take() {
            for r in &mut view.rows {
                let Some(before) = r.accounts.take() else { continue };
                let now = self.accounts.all.of(&r.name).into_iter().map(|a| {
                    let state = before.iter().find(|b| b.id == a.id).map(|b| b.state.clone());
                    Account::new(&a, state.unwrap_or(State::Checking))
                });
                *r = r.clone().over(now.collect());
            }
            self.looks.seen = Some(view);
            self.setup_again();
        }
        for at in 0..self.projects.len() {
            let all = &self.accounts.all;
            let p = &mut self.projects[at];
            if p.closed {
                continue;
            }
            p.roster.index.stale = true;
            let mut renamed = Vec::new();
            for a in &mut p.roster.agents {
                let named = all.shown(&a.who().0, &a.account);
                if a.named != named {
                    a.named = named;
                    renamed.push(a.pane);
                }
            }
            renamed.into_iter().for_each(|pane| self.tell_agent(at, pane));
            self.tell_agents(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use weft_core::harness::{Harness, Harnesses, fixture::file};
    use weft_proto::{Call, Line, Lines, PROTOCOL, SIGN_IN, SessionVerb};

    use super::{Session, Who};
    use crate::outside::{Machine, Outside};

    /// An app that keeps who is signed in, and its sessions, in the folder it
    /// is pointed at. Its login takes the email the person types.
    const APP: &str = r#"#!/bin/sh
cd "$APP_HOME" || exit 1
case "$1" in
  login) read -r who; [ -n "$who" ] && printf '{"email":"%s"}' "$who" > who.json; exit ;;
  logout) rm -f who.json; exit ;;
  status) exec cat who.json ;;
  plugin) echo '{"installed":[{"id":"rf","enabled":true}],"available":[]}'; exit ;;
  --version) echo 1.2.3; exit ;;
esac
while read -r line; do
  id=$(printf '%s\n' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"agentCapabilities\":{\"loadSession\":true}}}" ;;
    *'"session/new"'*) echo "new s$$" >> sessions; echo "{\"id\":$id,\"result\":{\"sessionId\":\"s$$\"}}" ;;
    *'"session/load"'*) echo load >> sessions; echo "{\"id\":$id,\"result\":{}}" ;;
    *stay*) ;;
    *'"session/prompt"'*) echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
"#;

    /// The machine, its programs run as they are, with no network.
    struct Offline;

    impl Outside for Offline {
        fn run_as(
            &self,
            account: Option<(&str, &str)>,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
            within: Duration,
        ) -> std::io::Result<std::process::Output> {
            Machine::default().run_as(account, program, args, cwd, within)
        }
        fn run_input(
            &self,
            _: &str,
            _: &[&str],
            _: &[u8],
        ) -> std::io::Result<std::process::Output> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn signed_in(&self, h: &Harness) -> (Option<bool>, Option<Who>) {
            Machine::default().signed_in(h)
        }
        fn sign_out(&self, h: &Harness) -> bool {
            Machine::default().sign_out(h)
        }
        fn limits(&self, _: &Harness, _: &Path) -> Option<Vec<weft_core::limits::Limit>> {
            None
        }
        fn offers(&self, _: &Harness, _: &Path, _: &Path) -> Option<weft_core::models::Offers> {
            None
        }
        fn on_path(&self, program: &str) -> bool {
            Machine::default().on_path(program)
        }
        fn release(&self, _: bool) -> Result<Value, String> {
            Err("offline".into())
        }
        fn sync(&self, _: &dyn Fn(ringframe::api::SyncStep)) -> Result<(), String> {
            Err("offline".into())
        }
        fn weft_release(&self, _: bool) -> Option<String> {
            None
        }
        fn check_program(&self, path: &str) -> Result<String, String> {
            Err(path.into())
        }
        fn newest(&self, _: &Path) -> Option<String> {
            None
        }
        fn fetch(
            &self,
            _: &str,
            _: &Path,
            _: &dyn Fn(u64),
            _: &std::sync::atomic::AtomicBool,
        ) -> Result<(), String> {
            Err("offline".into())
        }
        fn remote(&self) -> std::io::Result<std::process::ExitStatus> {
            Err(std::io::ErrorKind::NotFound.into())
        }
        fn service(&self) -> Option<crate::service::Service> {
            None
        }
    }

    struct Bench {
        dir: tempfile::TempDir,
        root: PathBuf,
        writer: UnixStream,
        lines: Lines<UnixStream>,
        calls: u64,
        view: Value,
        states: std::collections::BTreeMap<u64, Value>,
        rows: std::collections::BTreeMap<String, Value>,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::Builder::new().prefix("ac").tempdir_in("/tmp").unwrap();
            for made in ["proj", "own", "weft"] {
                std::fs::create_dir_all(dir.path().join(made)).unwrap();
            }
            let app = dir.path().join("app.sh");
            std::fs::write(&app, APP).unwrap();
            let mut table = file("grok");
            table["program"] = json!("/bin/sh");
            table["config"]["env"] = json!("APP_HOME");
            table["headless"]["command"] = json!([app, "headless"]);
            table["headless"].as_object_mut().unwrap().remove("replay");
            table.as_object_mut().unwrap().remove("servers");
            let list = json!([app, "plugin", "list"]);
            let of = file("claude-code");
            table["plugin"] = json!({"list": list, "listing": of["plugin"]["listing"]});
            let mut h = Harness::of("app", &table).unwrap();
            h.sign_in = serde_json::from_value(json!({
                "command": [app, "login"], "check": [app, "status"], "out": [app, "logout"],
                "who": {"command": [app, "status"], "email": "/email"},
            }))
            .unwrap();
            // SAFETY: nextest runs each test in a process of its own.
            unsafe { std::env::set_var("APP_HOME", dir.path().join("own")) };
            let (sock, config) = (dir.path().join("s"), dir.path().join("weft/config.toml"));
            let at = sock.clone();
            std::thread::spawn(move || {
                let world = std::sync::Arc::new(Offline);
                Session::serve_in(&at, &config, Some(Harnesses(vec![h])), world).unwrap();
            });
            let until = Instant::now() + Duration::from_secs(20);
            let writer = loop {
                if let Ok(stream) = UnixStream::connect(&sock) {
                    break stream;
                }
                assert!(Instant::now() < until, "no daemon");
                std::thread::sleep(Duration::from_millis(20));
            };
            let lines = Lines::new(writer.try_clone().unwrap());
            let root = dir.path().join("proj").canonicalize().unwrap();
            let (view, states, rows) = Default::default();
            let mut b = Bench { dir, root, writer, lines, calls: 0, view, states, rows };
            b.call(Call::Hello { client: "weft-desktop".into(), protocol: PROTOCOL }).unwrap();
            let path = b.root.display().to_string();
            b.call(Call::Open { path, rows: 24, cols: 80, raw: true }).unwrap();
            b.accounts();
            b
        }

        fn send(&mut self, call: Call) -> u64 {
            self.calls += 1;
            let line = Line::Call { id: self.calls, call };
            weft_proto::send(&mut self.writer, &line.encode()).unwrap();
            self.calls
        }

        /// The next line, when it answers this call.
        fn answer(&mut self, id: u64) -> Option<Result<Value, String>> {
            use weft_proto::Event;
            match self.lines.next().unwrap().expect("the daemon runs") {
                Line::Result { id: of, result } if of == id => return Some(Ok(result)),
                Line::Error { id: of, code, .. } if of == id => return Some(Err(code)),
                Line::Event(Event::Setup { view }) => self.view = view,
                Line::Event(Event::Session { state }) => {
                    drop(self.states.insert(state["pane"].as_u64().unwrap(), state));
                }
                Line::Event(Event::Agents { changed, gone, .. }) => {
                    gone.iter().for_each(|k| drop(self.rows.remove(k)));
                    for r in changed {
                        self.rows.insert(r.key(), json!(r));
                    }
                }
                _ => {}
            }
            None
        }

        fn call(&mut self, call: Call) -> Result<Value, String> {
            let id = self.send(call);
            loop {
                if let Some(answer) = self.answer(id) {
                    return answer;
                }
            }
        }

        fn setup(act: &str, account: &str, path: &str) -> Call {
            let (act, harness) = (act.to_string(), "app".to_string());
            Call::Setup { act, harness, path: path.into(), account: account.into(), light: false }
        }

        /// Add an account called `name`, in which `email` signs in.
        fn add(&mut self, name: &str, email: &str) -> Value {
            let id = self.send(Self::setup("account_add", "", name));
            self.send(Call::Input { pane: SIGN_IN, bytes: format!("{email}\r").into_bytes() });
            loop {
                if let Some(answer) = self.answer(id) {
                    return answer.unwrap()["account"].clone();
                }
            }
        }

        /// The accounts by name and state, once each app has answered.
        fn accounts(&mut self) -> Vec<(String, String, String)> {
            self.call(Self::setup("look", "", "")).unwrap();
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let state = |v: &Value| match v.as_object() {
                Some(of) => of.keys().next().unwrap().clone(),
                None => text(v),
            };
            let all = self.view["rows"][0]["accounts"].as_array().unwrap().iter();
            all.map(|a| (text(&a["name"]), text(&a["email"]), state(&a["state"]))).collect()
        }

        fn start(&mut self, account: Option<&str>, session: Option<&str>) -> Result<u64, String> {
            let (account, session) = (account.map(String::from), session.map(String::from));
            let call = Call::StartSession { harness: "app".into(), session, folder: None, account };
            Ok(self.call(call)?["pane"].as_u64().unwrap())
        }

        fn until(&mut self, what: &str, good: impl Fn(&Self) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !good(self) {
                assert!(Instant::now() < until, "{what}: {:?} {:?}", self.states, self.rows);
                self.call(Call::ConfigGet).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn say(&mut self, pane: u64, text: &str) {
            let verb = SessionVerb::Prompt { text: text.into(), step: None, files: vec![] };
            self.call(Call::Session { pane: pane as u32, verb }).unwrap();
        }

        /// The person says yes to the project, in the app as this folder has it.
        fn trust(&self, home: &Path) {
            let text = format!("[folders.\"{}\"]\ntrusted = true\n", self.root.display());
            std::fs::write(home.join("trusted_folders.toml"), text).unwrap();
        }

        fn made(&self) -> Vec<String> {
            let all = std::fs::read_dir(self.dir.path().join("weft/accounts/app"));
            let name = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().file_name();
            all.into_iter().flatten().map(|e| name(e).into_string().unwrap()).collect()
        }
    }

    fn three(a: &str, b: &str, c: &str) -> (String, String, String) {
        (a.into(), b.into(), c.into())
    }

    fn who(home: &Path) -> String {
        std::fs::read_to_string(home.join("who.json")).unwrap_or_default()
    }

    #[test]
    fn an_account_is_added_used_removed_and_comes_back_with_its_sessions() {
        let mut b = Bench::new();
        let own = b.dir.path().join("own");
        assert_eq!(b.accounts(), [three("Personal", "", "signed_out")]);

        // Nobody was signed in to the app's own folder: the first one is there.
        assert_eq!(b.add("Home", "ada@home.com"), "own");
        assert_eq!(who(&own), r#"{"email":"ada@home.com"}"#);
        let home = three("Home", "ada@home.com", "ready");
        assert_eq!(b.accounts(), std::slice::from_ref(&home));

        // Another gets a folder of its own; the app's own stays as it was.
        let work = b.add("Work", "ada@studio.com");
        let work = work.as_str().unwrap().to_string();
        assert_eq!(b.made(), std::slice::from_ref(&work));
        assert_eq!(who(&own), r#"{"email":"ada@home.com"}"#);
        assert_eq!(b.accounts(), [home.clone(), three("Work", "ada@studio.com", "ready")]);
        assert_eq!(b.call(Bench::setup("account_add", "", "work")), Err("account_taken".into()));
        assert_eq!(b.call(Bench::setup("account_rename", &work, " ")), Err("account_name".into()));
        b.call(Bench::setup("account_rename", &work, "Studio")).unwrap();
        assert_eq!(b.view["rows"][0]["accounts"][1]["name"], "Studio");

        // An agent runs as the one picked, and the next as the one used last.
        let folder = b.dir.path().join("weft/accounts/app").join(&work);
        b.trust(&own);
        let pane = b.start(Some(&work), None).unwrap();
        b.until("the app asks, as another account", |b| b.states[&pane]["runs"] == "untrusted");
        b.call(Call::Session { pane: pane as u32, verb: SessionVerb::End }).unwrap();
        b.trust(&folder);
        let pane = b.start(Some(&work), None).unwrap();
        b.until("it runs", |b| b.states[&pane]["runs"] == "headless");
        let named = json!({"id": work, "name": "Studio"});
        assert_eq!(b.states[&pane]["account"], named);
        assert!(std::fs::read_to_string(folder.join("sessions")).unwrap().starts_with("new"));
        assert!(!own.join("sessions").exists());
        let root = b.root.display().to_string();
        assert_eq!(b.view["last"][&root]["app"], json!(work));
        let next = b.start(None, None).unwrap();
        assert_eq!(b.states[&next]["account"], named);

        // Not taken away while it works.
        b.say(pane, "stay");
        b.until("it works", |b| b.states[&pane]["turn"] == true);
        assert_eq!(b.call(Bench::setup("account_remove", &work, "")), Err("turn_runs".into()));
        b.call(Call::Session { pane: pane as u32, verb: SessionVerb::End }).unwrap();
        b.until("it ended", |b| b.states[&pane]["runs"] == "ended");
        let session = b.states[&pane]["session"].as_str().unwrap().to_string();
        b.until("the next runs", |b| b.states[&next]["runs"] == "headless");
        b.say(next, "hello");
        let kept = b.states[&next]["session"].as_str().unwrap().to_string();
        let both = [&session, &kept].map(|id| format!("app/{id}"));
        let theirs = |b: &Bench, id: &String| b.rows.get(id).is_some_and(|r| r["account"] == named);
        b.until("they are listed", |b| both.iter().all(|id| theirs(b, id)));

        b.until("both rest", |b| b.states[&next]["turn"] == false);

        // Out of Weft with its sessions, and nothing of it deleted.
        b.call(Bench::setup("account_remove", &work, "")).unwrap();
        b.until("they are gone", |b| b.rows.is_empty() && b.states[&next]["runs"] == "closed");
        assert_eq!(b.accounts(), std::slice::from_ref(&home));
        assert_eq!(who(&folder), r#"{"email":"ada@studio.com"}"#);
        assert_eq!(b.start(None, Some(&session)), Err("no_account".into()));
        assert_eq!(b.start(Some(&work), None), Err("no_account".into()));

        // A login nobody finished leaves nothing.
        assert_eq!(b.add("Other", ""), Value::Null);
        assert_eq!(b.accounts(), std::slice::from_ref(&home));

        // The same person again: the account is back where it was, with a new
        // name and its sessions, and what they signed in to now is gone.
        assert_eq!(b.add("Office", "ada@studio.com"), json!(work));
        assert_eq!(b.accounts(), [home, three("Office", "ada@studio.com", "ready")]);
        let until = Instant::now() + Duration::from_secs(10);
        while b.made() != std::slice::from_ref(&work) {
            assert!(Instant::now() < until, "{:?}", b.made());
            std::thread::sleep(Duration::from_millis(20));
        }
        let office = json!({"id": work, "name": "Office"});
        b.until("they are back", |b| b.rows.values().any(|r| r["account"] == office));
        let again = b.start(None, Some(&kept)).unwrap();
        b.until("it goes on", |b| b.states[&again]["runs"] == "headless");
        assert_eq!(b.states[&again]["account"], office);
        assert!(std::fs::read_to_string(folder.join("sessions")).unwrap().contains("load"));
    }

    #[test]
    fn the_first_account_can_be_removed_too_and_then_the_app_is_not_ready() {
        let mut b = Bench::new();
        assert_eq!(b.add("Home", "ada@home.com"), "own");
        b.call(Bench::setup("account_remove", "own", "")).unwrap();
        assert!(b.accounts().is_empty());
        assert_eq!(b.view["rows"][0]["state"], "no_account");
        assert_eq!(b.start(None, None), Err("no_account".into()));
        let own = b.dir.path().join("own");
        assert_eq!(who(&own), r#"{"email":"ada@home.com"}"#, "still signed in outside Weft");
        assert_eq!(b.add("Again", "ada@home.com"), "own");
        assert_eq!(b.accounts(), [three("Again", "ada@home.com", "ready")]);
        b.start(None, None).unwrap();
    }
}
