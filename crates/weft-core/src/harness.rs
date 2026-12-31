//! The harnesses Weft can run, and how to find and prepare one.
//!
//! Weft names no harness. Everything it knows about one comes from
//! that harness's Weft harness file, `~/.fab7/weft/harnesses/<id>.toml`,
//! shipped by fab7, read by the daemon and handed to every client: the name a
//! person reads, the program, where it keeps its configuration, the plugin
//! commands, and how to resume a session. A harness with no file is not
//! offered. RingFrame's own facts about a harness, such as how its skills are
//! typed, stay in RingFrame's profile and are asked of RingFrame. Weft asks a
//! harness through its own documented commands.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `[skills]`: how a step names a skill so the harness calls it (`{name}`
/// the skill's name). Where it finds one is the harness's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skills {
    pub invoke: String,
    /// How it names a skill of Fab7's `rf` plugin, where the harness puts a
    /// plugin's name before its skills'; else as `invoke`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

/// `[native]`: where the harness keeps an agent's own definition, as a
/// file in the home repo, and how its lead spawns one (`{name}` the agent's
/// name): a team's native agents run as its subagents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Native {
    pub dir: String,
    pub ext: String,
    pub spawn: String,
}

impl Native {
    /// The agent's definition, relative to the home repo.
    pub fn file(&self, agent: &str) -> String {
        format!("{}/{agent}.{}", self.dir, self.ext)
    }

    /// How the lead spawns it, in words.
    pub fn spawn(&self, agent: &str) -> String {
        self.spawn.replace("{name}", agent)
    }
}

impl Skills {
    /// What the person would type to call the `rf` plugin's skill `name`.
    pub fn plugin(&self, name: &str) -> String {
        self.plugin.as_deref().unwrap_or(&self.invoke).replace("{name}", name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Harness {
    /// The name RingFrame records, which is what everything else keys on:
    /// its harness file's name.
    pub name: String,
    /// The name a person reads.
    pub title: String,
    /// The executable, as it is found on `PATH`.
    pub program: String,
    /// The release of it that Weft was last checked on.
    #[serde(default)]
    pub verified: Option<String>,
    /// The words that always follow the program, for a harness reached
    /// through another command: every command Weft runs for
    /// it starts with them, and finding it on `PATH` looks for the program
    /// alone. Empty for most.
    #[serde(default)]
    pub args: Vec<String>,
    /// The variable that moves this harness's configuration home, when it
    /// has one.
    pub config_env: Option<String>,
    /// Where it lives when that variable is unset, under the person's home.
    pub config_default: String,
    /// The folder of the account it is run as, when that is not its own.
    #[serde(skip)]
    pub home: Option<PathBuf>,
    /// Asks the harness what plugins it has, as JSON.
    pub list: Vec<String>,
    /// Adds the marketplace the `rf` plugin is published in, when the
    /// harness has marketplaces to add.
    pub add_marketplace: Option<Vec<String>>,
    /// Installs the plugin itself, when there is a source to install it from.
    pub install_plugin: Option<Vec<String>>,
    /// Refreshes this harness's copy of the marketplace, when it keeps one.
    pub update_marketplace: Option<Vec<String>>,
    /// Moves the installed plugin to the marketplace's version, when it can.
    pub update_plugin: Option<Vec<String>>,
    /// Takes the plugin out, and the marketplace: a marketplace pinned to a release
    /// (`{release}` in `add_marketplace`) moves to another release by being added again.
    pub uninstall_plugin: Option<Vec<String>>,
    pub remove_marketplace: Option<Vec<String>>,
    /// How what `list` answers reads, when the file says: without it, Weft
    /// cannot tell whether the plugin is there.
    pub listing: Option<Listing>,
    /// Where the installed plugin's `plugin.json` is, under the harness's
    /// configuration home, for a harness whose listing gives no version. A
    /// `*` stands for any one folder; the newest match is read.
    #[serde(default)]
    pub manifest: Option<String>,
    /// How a step names a skill.
    #[serde(default)]
    pub skills: Option<Skills>,
    /// Its own subagents, for a team's native agents.
    pub native: Option<Native>,
    /// How this harness is told to pick a recorded session back up. The id is
    /// appended.
    pub resume: Vec<String>,
    /// Variables an agent's pane does not inherit from the daemon.
    #[serde(default)]
    pub unset_env: Vec<String>,
    /// What each of its hooks means (`[signal]`). Without it the
    /// harness gives no state and forwards nothing.
    #[serde(default)]
    pub signal: Option<crate::signal::Signal>,
    /// Its own server's event stream (`[listen]`), when it keeps
    /// one: Weft listens to it for its sessions' turns.
    #[serde(default)]
    pub listen: Option<crate::listen::Listen>,
    /// Words that, all in its program's arguments, mark it as its shared server,
    /// which holds every session and so is no session's process.
    #[serde(default)]
    pub server_args: Vec<String>,
    /// How its own transcript reads as a conversation (`[conversation]`).
    /// Without it, its conversation cannot be shown.
    #[serde(default)]
    pub conversation: Option<crate::conversation::Conversation>,
    /// What Settings offers an Eval judge that runs in it (`[eval]`).
    /// Without it, Settings offers the common efforts and a typed model.
    #[serde(default)]
    pub eval: Option<Eval>,
    /// Where it records the folders its person trusts (`[trust]`).
    #[serde(default)]
    pub trust: Option<crate::trust::Trust>,
    /// The MCP servers a project names, when it starts them unasked with no
    /// terminal (`[servers]`).
    #[serde(default)]
    pub servers: Option<crate::servers::Servers>,
    /// How it runs a session with no terminal (`[headless]`): every agent
    /// runs so.
    pub headless: crate::headless::Headless,
    /// Its own login, and how it says whether someone is signed in
    /// (`[sign_in]`).
    #[serde(default)]
    pub sign_in: Option<SignIn>,
    /// Its command for each step a person can pick for a message (`[steps]`).
    #[serde(default)]
    pub steps: crate::steps::Commands,
}

/// A harness's own login. Weft never sees what is typed there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    /// The words after the program that open it.
    pub command: Vec<String>,
    /// The words that exit 0 when someone is signed in, for a harness that
    /// does not say it in its protocol.
    #[serde(default)]
    pub check: Vec<String>,
    /// How it says who that is.
    #[serde(default)]
    pub who: Option<WhoSays>,
    /// The words that sign out.
    #[serde(default)]
    pub out: Vec<String>,
}

/// Who is signed in, in the JSON of a command of the harness's; without one,
/// in its protocol's answer about the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhoSays {
    #[serde(default)]
    pub command: Vec<String>,
    /// Where the email is, as a JSON pointer.
    pub email: String,
    /// Where the organisation is, for a harness that has them.
    #[serde(default)]
    pub org: Option<String>,
}

impl WhoSays {
    pub fn read(&self, said: &Value) -> crate::accounts::Who {
        let text = |at: &str| {
            let said = said.pointer(at)?.as_str().map(str::trim)?;
            (!said.is_empty()).then(|| said.to_string())
        };
        crate::accounts::Who { email: text(&self.email), org: self.org.as_deref().and_then(text) }
    }
}

/// What an Eval judge in a harness takes, for Settings to offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eval {
    /// The efforts a judge can be set to, in order.
    pub efforts: Vec<String>,
    /// What a judge's effort changes there.
    pub effort: EffortReaches,
    /// The models a judge can be given; none: it runs on the session's.
    #[serde(default)]
    pub models: Vec<String>,
    /// Any other model may be typed too.
    #[serde(default)]
    pub model_typed: bool,
    /// Each judge's effort when none is set.
    pub default: JudgeEfforts,
}

/// What a judge's effort changes: the model's own reasoning (and how far the
/// judge looks), or only how far it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffortReaches {
    Model,
    Lookups,
}

/// An effort for each of Eval's judges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgeEfforts {
    pub read: String,
    pub question: String,
}

/// How a harness's plugin listing reads: the lists holding what it has
/// installed, the lists holding what it could install, the field that names
/// a plugin in either, and the fields of a row that say it is off when false.
/// A list named `.` is the listing itself, for a harness that answers with a
/// bare array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub installed: Vec<String>,
    pub available: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub on: Vec<String>,
    /// The names that say RingFrame is set up, every one of them listed as
    /// installed and on, for a harness whose listing never names the plugin
    /// as such (it lists skills, or marketplaces). Empty: the plugin itself.
    #[serde(default)]
    pub want: Vec<String>,
    /// What `list` prints instead of JSON when nothing is installed, for a
    /// harness that says so in words.
    #[serde(default)]
    pub none: Option<String>,
    /// The field naming a row's marketplace, for a listing that keeps it apart
    /// from the plugin's name: the row is then named `name@marketplace`.
    #[serde(default)]
    pub marketplace: Option<String>,
    /// The field saying whether a row is installed, for a listing that keeps
    /// what is installed and what is available in one list: a row is installed
    /// when it reads `installed`, and available otherwise.
    #[serde(default)]
    pub status: Option<String>,
}

/// The marketplace and plugin RingFrame publishes. Named here once.
pub const MARKETPLACE: &str = "fab7";
pub const PLUGIN: &str = "rf@fab7";

impl Harness {
    /// One harness from its Weft harness file, `<id>.toml`, as a table. A
    /// file missing a field Weft needs defines none.
    pub fn of(id: &str, p: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let argv = |v: &Value| -> Option<Vec<String>> {
            v.as_array()?.iter().map(|a| a.as_str().map(str::to_string)).collect()
        };
        let plugin = &p["plugin"];
        Some(Harness {
            name: Some(id).filter(|id| !id.is_empty())?.to_string(),
            title: text(&p["title"])?,
            program: text(&p["program"])?,
            verified: text(&p["verified"]),
            args: argv(&p["args"]).unwrap_or_default(),
            config_env: text(&p["config"]["env"]),
            config_default: text(&p["config"]["default"])?,
            home: None,
            list: argv(&plugin["list"])?,
            add_marketplace: argv(&plugin["add_marketplace"]),
            install_plugin: argv(&plugin["install"]),
            update_marketplace: argv(&plugin["update_marketplace"]),
            update_plugin: argv(&plugin["update"]),
            uninstall_plugin: argv(&plugin["uninstall"]),
            remove_marketplace: argv(&plugin["remove_marketplace"]),
            listing: serde_json::from_value(plugin["listing"].clone()).ok(),
            manifest: text(&plugin["manifest"]),
            // One that does not read leaves the harness offered, without it.
            skills: serde_json::from_value(p["skills"].clone()).ok(),
            native: serde_json::from_value(p["native"].clone()).ok(),
            resume: argv(&p["resume"])?,
            unset_env: argv(&p["unset_env"]).unwrap_or_default(),
            signal: crate::signal::Signal::of(&p["signal"]),
            listen: crate::listen::Listen::of(&p["listen"]),
            server_args: argv(&p["server_args"]).unwrap_or_default(),
            // A table that does not read (no `verified`) defines no harness.
            conversation: match &p["conversation"] {
                Value::Null => None,
                table => Some(crate::conversation::Conversation::of(table)?),
            },
            // One that does not read leaves the harness offered, without it.
            eval: serde_json::from_value(p["eval"].clone()).ok(),
            trust: crate::trust::Trust::of(&p["trust"]),
            servers: serde_json::from_value(p["servers"].clone()).ok(),
            headless: crate::headless::Headless::of(&p["headless"])?,
            sign_in: serde_json::from_value(p["sign_in"].clone()).ok(),
            steps: serde_json::from_value(p["steps"].clone()).unwrap_or_default(),
        })
    }

    /// The rule itself, separated from the environment so it can be tested
    /// without setting a variable every other test in the binary can see.
    /// `set` is the value of `config_env`; a harness with no variable has
    /// nothing that moves its home.
    pub fn config_home_from(&self, set: Option<std::ffi::OsString>, home: PathBuf) -> PathBuf {
        match set.filter(|_| self.config_env.is_some()) {
            Some(set) if !set.is_empty() => PathBuf::from(set),
            _ => home.join(&self.config_default),
        }
    }

    /// Whether the person can have several accounts of it: it keeps each in a
    /// folder it is pointed at, and has a login.
    pub fn has_accounts(&self) -> bool {
        self.config_env.is_some() && self.sign_in.is_some()
    }

    /// It, run as the account whose folder is `home`; none is its own.
    pub fn at(&self, home: Option<PathBuf>) -> Self {
        Harness { home: home.filter(|_| self.has_accounts()), ..self.clone() }
    }

    /// What its processes are given to run as its account.
    pub fn env(&self) -> Option<(&str, String)> {
        let home = self.home.as_ref()?.to_string_lossy().into_owned();
        Some((self.config_env.as_deref()?, home))
    }

    /// The words after the program for one of its commands: its `args`, then
    /// the command's own.
    pub fn argv(&self, command: &[String]) -> Vec<String> {
        self.args.iter().chain(command).cloned().collect()
    }
}

/// Every harness Weft has a file for, in the order of their names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Harnesses(pub Vec<Harness>);

impl Harnesses {
    /// Every harness file, by id and text. One that does not parse, or is
    /// missing a field Weft needs, defines no harness and is named in what
    /// comes back second, so that it can be said once.
    pub fn read(files: Vec<(String, String)>) -> (Self, Vec<String>) {
        let (mut read, mut unread) = (Vec::new(), Vec::new());
        for (id, text) in files {
            let table = text.parse::<toml::Table>().ok().and_then(|t| serde_json::to_value(t).ok());
            match table.and_then(|t| Harness::of(&id, &t)) {
                Some(h) => read.push(h),
                None => unread.push(id),
            }
        }
        // By the name a person reads, A to Z: every list of harnesses Weft
        // shows is in this order.
        read.sort_by_key(|h| h.title.to_lowercase());
        (Harnesses(read), unread)
    }

    /// The harness RingFrame records under this name, if Weft has its file.
    pub fn find(&self, name: &str) -> Option<&Harness> {
        self.0.iter().find(|h| h.name == name)
    }

    /// The harness a command line starts, by its program name. `weft .
    /// "<program> --its --own --args"` names a harness the way a person would.
    pub fn for_program(&self, program: &str) -> Option<&Harness> {
        let file = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
        self.0.iter().find(|h| file(&h.program) == file(program))
    }

    /// Each harness's program where the person said it is, for those they
    /// named: everything that runs it, runs it from there.
    pub fn with_programs(mut self, program: impl Fn(&str) -> Option<String>) -> Self {
        for h in &mut self.0 {
            if let Some(p) = program(&h.name) {
                h.program = p;
            }
        }
        self
    }

    pub fn iter(&self) -> impl Iterator<Item = &Harness> {
        self.0.iter()
    }

    /// The names a person reads, for a sentence: "A or B".
    pub fn titles(&self) -> String {
        let t: Vec<&str> = self.0.iter().map(|h| h.title.as_str()).collect();
        match t.as_slice() {
            [] => "a harness Weft has a harness file for".into(),
            [one] => (*one).into(),
            [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        }
    }
}

/// Test fixtures: Weft's own fixture harness files, read the way the daemon
/// reads `~/.fab7/weft/harnesses/`, so every harness test runs on file-loaded
/// data. Built only for tests, and for the crates above that ask for
/// `fixtures`.
#[cfg(any(test, feature = "fixtures"))]
pub mod fixture {
    use super::*;

    /// The text of a fixture harness file: `claude-code`, `codex`, `antigravity` or `grok`.
    pub fn text(name: &str) -> &'static str {
        match name {
            "claude-code" => include_str!("../tests/fixtures/harnesses/claude-code.toml"),
            "codex" => include_str!("../tests/fixtures/harnesses/codex.toml"),
            "antigravity" => include_str!("../tests/fixtures/harnesses/antigravity.toml"),
            "grok" => include_str!("../tests/fixtures/harnesses/grok.toml"),
            other => panic!("no fixture harness file {other}"),
        }
    }

    /// One fixture harness file, as a table to change and read with `of`.
    pub fn file(name: &str) -> Value {
        serde_json::to_value(text(name).parse::<toml::Table>().expect("toml")).expect("json")
    }

    /// The `[conversation]` of a stand-in for any harness: a line for each
    /// thing said or done, with its time, as `conversation/stand-in.jsonl` has.
    pub const RECORD: &str = r#"
verified = "stand-in"
path = "transcript_path"
find = "sessions/*/{session}/record.jsonl"
time = "at"
person = { when = { by = "person" }, text = "text" }
agent = { when = { by = "agent" }, text = "text" }
steps = { when = { by = "step" }, tool = "tool", input = "input", call = "call" }
outcomes = { when = { by = "outcome" }, call = "call", failed = { failed = true } }
"#;

    pub fn record() -> Value {
        serde_json::to_value(RECORD.parse::<toml::Table>().expect("toml")).expect("json")
    }

    /// Claude Code and Codex, as the daemon would read them.
    pub fn harnesses() -> Harnesses {
        let files = ["claude-code", "codex"].map(|n| (n.to_string(), text(n).to_string()));
        Harnesses::read(files.to_vec()).0
    }
}

#[cfg(test)]
mod tests {

    /// Each harness file says how a step names a skill and how it names one
    /// of Fab7's `rf` plugin, and nothing of where its skills or MCP servers
    /// live: those are the harness's own.
    #[test]
    fn each_harness_file_says_only_how_a_skill_is_named() {
        let plugin = [
            ("claude-code", "/rf:weave"),
            ("codex", "$rf:weave "),
            ("antigravity", "/rf:weave"),
            ("grok", "/weave"),
        ];
        for (id, weave) in plugin {
            let h = Harness::of(id, &fixture::file(id)).expect(id);
            let skills = h.skills.unwrap_or_else(|| panic!("{id} has no [skills]"));
            assert!(skills.invoke.contains("{name}"), "{id}: {}", skills.invoke);
            assert_eq!(skills.plugin("weave"), weave, "{id}");
            let file = fixture::file(id);
            assert!(file.get("mcp").is_none(), "{id} has an [mcp]");
            let keys: Vec<&String> = file["skills"].as_object().unwrap().keys().collect();
            assert_eq!(keys, ["invoke", "plugin"], "{id}");
        }
    }

    /// `[native]` says where an agent's own definition lives in the home
    /// repo and how the lead spawns it; a harness without it has none.
    #[test]
    fn native_names_an_agents_definition_file_and_how_to_spawn_it() {
        let mut file = fixture::file("claude-code");
        let native = Harness::of("claude-code", &file).unwrap().native.unwrap();
        assert_eq!(native.file("implementer"), ".claude/agents/implementer.md");
        assert_eq!(
            native.spawn("implementer"),
            "the Agent tool with subagent_type \"implementer\""
        );
        file.as_object_mut().unwrap().remove("native");
        assert_eq!(Harness::of("claude-code", &file).unwrap().native, None);
    }

    /// Codex's `[listen]` reads what its server said (Codex 0.162): a turn running,
    /// an interrupted one idle, an unloaded thread nothing.
    #[test]
    fn codex_listens_to_what_its_server_said() {
        let codex = Harness::of("codex", &fixture::file("codex")).expect("codex");
        let l = codex.listen.expect("a [listen]");
        let said = |line: &str| {
            l.heard(&serde_json::from_str(line).unwrap()).map(|h| (h.session, h.state, h.workspace))
        };
        let t = "01a12e8f-7e5f-73c2-84fe-b717d7b49322";
        assert_eq!(
            said(&format!(
                r#"{{"method":"thread/status/changed","params":{{"threadId":"{t}","status":{{"type":"active","activeFlags":[]}}}},"emittedAtMs":1791782530983}}"#
            )),
            Some((t.into(), "working".into(), None))
        );
        assert_eq!(
            said(&format!(
                r#"{{"method":"thread/status/changed","params":{{"threadId":"{t}","status":{{"type":"active","activeFlags":["waitingOnApproval"]}}}}}}"#
            )),
            Some((t.into(), "waiting".into(), None))
        );
        assert_eq!(
            said(&format!(
                r#"{{"method":"thread/status/changed","params":{{"threadId":"{t}","status":{{"type":"idle"}}}},"emittedAtMs":1791782534750}}"#
            )),
            Some((t.into(), "turn_ended".into(), None))
        );
        // A turn the model's provider failed ends too: its server says systemError, never idle.
        assert_eq!(
            said(&format!(
                r#"{{"method":"thread/status/changed","params":{{"threadId":"{t}","status":{{"type":"systemError"}}}}}}"#
            )),
            Some((t.into(), "turn_ended".into(), None))
        );
        assert_eq!(
            said(&format!(
                r#"{{"method":"thread/status/changed","params":{{"threadId":"{t}","status":{{"type":"notLoaded"}}}}}}"#
            )),
            None
        );
        // A new session, as the harness's own TUI starts: ready, in its working directory.
        // The server's own short sessions (a title) are not one.
        let started = |ephemeral: bool, source: &str| {
            format!(
                r#"{{"method":"thread/started","params":{{"thread":{{"id":"{t}","cwd":"/work/weft","ephemeral":{ephemeral},"threadSource":"{source}","status":{{"type":"idle"}},"turns":[]}}}}}}"#
            )
        };
        assert_eq!(
            said(&started(false, "user")),
            Some((t.into(), "ready".into(), Some("/work/weft".into())))
        );
        assert_eq!(said(&started(true, "thread_title")), None);
    }
    use super::fixture::{file, harnesses, text};
    use super::*;

    /// A harness reached through another command: its `args` follow the
    /// program in every command line Weft builds, and the program alone is
    /// what is looked for and what a person's path replaces.
    #[test]
    fn args_follow_the_program_everywhere_it_runs() {
        let mut p = file("codex");
        p["program"] = serde_json::json!("launcher");
        p["args"] = serde_json::json!(["agent"]);
        let h = Harness::of("via", &p).expect("a harness");
        assert_eq!(h.argv(&h.list)[..4], ["agent", "plugin", "list", "--json"]);
        let all = Harnesses(vec![h]).with_programs(|_| Some("/opt/launcher".into()));
        let moved = all.find("via").unwrap();
        assert_eq!(moved.program, "/opt/launcher");
        assert!(all.for_program("launcher").is_some(), "named by its program, not its args");

        let plain = Harness::of("codex", &file("codex")).unwrap();
        assert!(plain.args.is_empty(), "absent means none");
        assert_eq!(plain.argv(&["x".into()]), ["x"]);
    }

    #[test]
    fn the_harnesses_are_the_ones_the_profiles_define() {
        let all = harnesses();
        let names: Vec<_> = all.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["claude-code", "codex"]);
        assert_eq!(all.find("claude-code").map(|h| h.program.as_str()), Some("claude"));
        assert_eq!(all.find("codex").map(|h| h.title.as_str()), Some("Codex"));
        assert!(all.find("aider").is_none(), "nothing without a file");
        assert_eq!(all.titles(), "Claude Code or Codex");
    }

    #[test]
    fn a_command_line_names_its_harness_the_way_a_person_would() {
        let all = harnesses();
        assert_eq!(all.for_program("claude").map(|h| h.name.as_str()), Some("claude-code"));
        assert_eq!(
            all.for_program("/opt/homebrew/bin/codex").map(|h| h.name.as_str()),
            Some("codex")
        );
        assert!(all.for_program("bash").is_none());
    }

    #[test]
    fn a_configuration_home_follows_the_harnesses_own_variable() {
        let all = harnesses();
        let home = PathBuf::from("/home/someone");
        for (name, var, set, unset) in [
            ("claude-code", "CLAUDE_CONFIG_DIR", "/elsewhere/claude", "/home/someone/.claude"),
            ("codex", "CODEX_HOME", "/elsewhere/codex", "/home/someone/.codex"),
        ] {
            let h = all.find(name).expect(name);
            assert_eq!(h.config_env.as_deref(), Some(var));
            assert_eq!(h.config_home_from(Some(set.into()), home.clone()), PathBuf::from(set));
            assert_eq!(h.config_home_from(None, home.clone()), PathBuf::from(unset));
            assert_eq!(
                h.config_home_from(Some("".into()), home.clone()),
                PathBuf::from(unset),
                "an empty variable is not a path"
            );
        }
    }

    #[test]
    fn every_harness_is_asked_for_json_so_nothing_parses_a_table() {
        for h in harnesses().iter() {
            assert!(h.list.iter().any(|a| a == "--json"), "{} must answer in JSON", h.name);
            assert_eq!(h.list[0], "plugin");
        }
    }

    #[test]
    fn unset_env_is_each_harnesses_own_list() {
        let all = harnesses();
        let claude = &all.find("claude-code").expect("claude").unset_env;
        assert!(claude.iter().any(|v| v == "CLAUDE_CODE_CHILD_SESSION"));
        assert!(all.find("codex").expect("codex").unset_env.is_empty());
    }

    /// A harness keeps its configuration where it keeps it, whether or not a
    /// variable moves it, and may have no marketplace to add: a profile says
    /// only what is true of it, and Weft asks nothing it has no command for.
    #[test]
    fn a_harness_may_have_no_configuration_variable_and_no_marketplace_commands() {
        let mut p = file("codex");
        p["config"] = serde_json::json!({"default": ".elsewhere/agent"});
        p["plugin"]["add_marketplace"] = Value::Null;
        p["plugin"]["update_marketplace"] = Value::Null;
        let h = Harness::of("codex", &p).expect("still a harness");
        assert_eq!(h.config_env, None);
        let home = PathBuf::from("/home/someone");
        assert_eq!(
            h.config_home_from(Some("/set".into()), home.clone()),
            PathBuf::from("/home/someone/.elsewhere/agent"),
            "no variable, so nothing set moves it"
        );
        assert_eq!(h.add_marketplace, None);
        assert_eq!(h.update_marketplace, None);
    }

    /// What Settings offers a judge comes from `[eval]`; a file without it,
    /// or with one that does not read, is still a harness, with none.
    #[test]
    fn eval_says_what_a_judge_takes_and_a_file_without_it_still_reads() {
        let eval = |name: &str| Harness::of(name, &file(name)).expect("a harness").eval;
        let claude = eval("claude-code").expect("claude's [eval]");
        assert_eq!(claude.efforts, ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(claude.effort, EffortReaches::Model);
        assert_eq!(claude.models, ["haiku", "sonnet", "opus", "fable"]);
        assert!(!claude.model_typed);
        assert_eq!(
            (claude.default.read.as_str(), claude.default.question.as_str()),
            ("medium", "medium")
        );
        let codex = eval("codex").expect("codex's [eval]");
        assert!(codex.models.is_empty() && codex.model_typed, "any model is typed");
        assert_eq!(eval("grok").expect("grok's [eval]").effort, EffortReaches::Model);

        let mut p = file("codex");
        p.as_object_mut().unwrap().remove("eval");
        assert_eq!(Harness::of("codex", &p).expect("still a harness").eval, None);
        p["eval"] = serde_json::json!({"efforts": ["low"], "effort": "sometimes"});
        assert_eq!(Harness::of("codex", &p).expect("still a harness").eval, None, "unread");
    }

    /// A made-up harness, from its file alone, is read and offered.
    #[test]
    fn a_made_up_harness_is_read_from_its_file_alone() {
        let zed = text("codex")
            .replace("program = \"codex\"", "program = \"zed-agent\"")
            .replace("title = \"Codex\"", "title = \"Zed Agent\"")
            .replace("resume = [\"resume\"]", "resume = [\"--thread\"]");
        let files = vec![
            ("claude-code".to_string(), text("claude-code").to_string()),
            ("zed-agent".to_string(), zed),
        ];
        let (all, unread) = Harnesses::read(files);
        assert!(unread.is_empty());
        let h = all.for_program("zed-agent").expect("offered");
        assert_eq!(h.name, "zed-agent", "named by its file");
        assert_eq!(h.resume, ["--thread"]);
        assert_eq!(all.titles(), "Claude Code or Zed Agent");
    }

    /// A harness file that is missing, broken or short of a field leaves the
    /// others offered, and is named so it can be said.
    #[test]
    fn a_broken_harness_file_leaves_the_others_offered() {
        let files = vec![
            ("broken".to_string(), "title = [not toml".to_string()),
            ("claude-code".to_string(), text("claude-code").to_string()),
            ("half".to_string(), "title = \"Half\"\nprogram = \"half\"\n".to_string()),
        ];
        let (all, unread) = Harnesses::read(files);
        assert_eq!(all.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["claude-code"]);
        assert_eq!(unread, ["broken", "half"]);
        let mut broken = file("codex");
        broken["plugin"] = Value::Null;
        assert_eq!(Harness::of("codex", &broken), None, "a file missing a field defines none");
        assert!(
            Harness::of("antigravity", &file("antigravity")).is_some(),
            "no marketplace, no install: still one"
        );
    }

    /// Every agent runs with no terminal: a file that says nothing of how
    /// defines no harness Weft can run.
    #[test]
    fn a_harness_file_with_no_headless_table_defines_none() {
        for name in ["claude-code", "codex", "grok", "antigravity"] {
            let mut terminal_only = file(name);
            terminal_only.as_object_mut().unwrap().remove("headless");
            assert_eq!(Harness::of(name, &terminal_only), None, "{name}");
        }
    }
}
