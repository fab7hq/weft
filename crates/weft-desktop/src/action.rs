//! What a click or a key asks the desktop to do, by the part of the window it
//! belongs to. Projects are named by their folder's full path.

use std::path::PathBuf;

use weft_core::steps::Step;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Window(WindowAct),
    Tree(TreeAct),
    Bar(BarAct),
    Sheet(SheetAct),
    Pane(PaneAct),
    File(FileAct),
    Team(TeamAct),
}

/// Where the keyboard goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    /// The terminal of the agent in front, when one shows; else nothing here.
    #[default]
    Terminal,
    Search,
    /// The agent in front's message field.
    Message,
    /// The person's own words for one part of what the agent in front asks.
    Request(usize),
    /// A setting typed in Settings (a role's model).
    Setting,
    /// The Seal's question that takes the person's own words.
    SealWords,
    /// A team's staged step, its words being changed.
    TeamRow,
    /// A button or a row, which the window knows by what it does.
    Button,
}

/// The top bar, `☰` and the window itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowAct {
    ToggleSidebar,
    ToggleMenu,
    ClosePopovers,
    ToggleTurbo,
    ToggleStartAtLogin,
    /// Per-device appearance: System, Light or Dark.
    SetAppearance(weft_core::state::Appearance),
    /// Pick a folder to open as a project.
    OpenProject,
    OpenUpdates,
    OpenRemote,
    OpenSettings,
    /// The bell: its Notifications opened or closed.
    ToggleNotices,
    /// A notification opened: what it is about in front.
    OpenNotice(Notified),
    /// Every notification that asks nothing, put away.
    ClearNotices,
    RequestQuit,
    /// The system's own page of which apps may use the microphone.
    MicSettings,
    /// These words, to the clipboard.
    Copy(String),
    Focus(Focus),
}

/// What a notification is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notified {
    /// An agent whose turn waits for the person, by its pane.
    Agent { project: PathBuf, pane: u32 },
    /// A team's card or staged step, by its id.
    Team { project: PathBuf, weave: String, id: String },
    /// A piece of a team's work, ended.
    Work { project: PathBuf, weave: String, item: String },
    /// An Eval that ended.
    Eval { project: PathBuf, eval: String },
    /// Remote, whose address is late.
    Remote,
    /// A device asking to be allowed, whose question is under the window.
    Device,
    /// A project that did not open.
    Project(PathBuf),
    /// What Updates lists as behind.
    Updates,
}

/// Settings' sections, listed beside the one shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Steps,
    Voice,
    Eval,
    Apps,
}

/// A switch in Settings that only the machine has (Turbo and Start at login
/// are ☰'s too, so they are its acts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Notify,
}

/// The tree's rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeAct {
    SelectProject(PathBuf),
    ToggleProject(PathBuf),
    CloseProject(PathBuf),
    /// Pick the agent app to start in this project.
    NewAgent(PathBuf),
    /// A project row's ⋯: closing it.
    ToggleProjectMenu(PathBuf),
    StartAgent {
        project: PathBuf,
        harness: String,
        /// None is the one used last.
        account: Option<String>,
    },
    /// An agent, by its session, and its pane while one shows it.
    SelectAgent {
        project: PathBuf,
        session: String,
        pane: Option<u32>,
    },
    /// A page more of a project's earlier sessions, or of what the search
    /// found among them.
    MoreEarlier(PathBuf),
    /// The read of a project's earlier sessions that failed, sent again.
    EarlierAgain(PathBuf),
    /// Work recorded before 0.9, by its root Ask, to be read.
    SelectWork {
        project: PathBuf,
        unit: String,
    },
    /// An Ask's own Details, from its unit's workflow.
    SelectAsk {
        project: PathBuf,
        unit: String,
    },
    SelectEval {
        project: PathBuf,
        eval: String,
    },
    /// A project's History in the tree's place, and back to the tree.
    History(PathBuf),
    LeaveHistory,
    SelectSeal {
        project: PathBuf,
        seal: String,
    },
    ClearSearch,
}

/// How a staged prompt is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    No,
    Yes,
}

/// The bar along the window's foot, and what it asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarAct {
    Cancel,
    /// The act a confirmation holds, done on the person's word.
    Proceed,
    /// The Seal's tick for a Git note, on or off again.
    SealNote,
    /// Undo's commit to put the work back to, by its place in the list.
    PickCommit(usize),
    /// Undo's yes: the work back to the commit picked.
    Undo,
    Resolve {
        project: PathBuf,
        pending: String,
        answer: Answer,
    },
    /// A list of the Eval dialog, opened or closed.
    EvalMenu(crate::eval_dialog::EvalMenu),
    /// Who reads it; on which of its app's models; how hard.
    EvalReader(String),
    EvalModel(String),
    EvalEffort(String),
    /// Start the Eval, as its dialog says.
    EvalProceed,
    PickDisposition {
        project: PathBuf,
        eval: String,
        disposition: String,
    },
    PickReason {
        project: PathBuf,
        eval: String,
        disposition: String,
        reason: Option<String>,
    },
    ConfirmSeal {
        project: PathBuf,
        eval: String,
        disposition: String,
        reason: Option<String>,
    },
    /// An answer to the Seal's question shown: picked, never sent.
    SealAnswer(String),
    /// One of the readings of the question shown, picked as the person's words.
    SealReading(usize),
    /// On to the Seal's next question, or to its review after the last.
    SealNext,
    SealBack,
    /// From the Seal's review, back to one question to change its answer.
    SealChange(usize),
    LeaveRunningAndQuit,
    StopAgentsAndQuit,
    AllowDevice {
        device: String,
        yes: bool,
    },
    EndAgent {
        project: PathBuf,
        pane: u32,
    },
}

/// The sheets that take the workspace's place, and the docked Ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetAct {
    /// An agent opened from the page shown: its pane, with a line back to
    /// the page.
    OpenAgent(Box<Action>),
    /// The line of a Git note that was not added, put away.
    NoteSeen,
    /// What was said of an act not known to be done is read.
    NotKnownSeen,
    /// Put the rejected work this Eval read back as it was: its dialog.
    Undo {
        project: PathBuf,
        eval: String,
    },
    /// The agent app to start, and as which of its accounts: none is the one
    /// used last.
    PickStart {
        app: String,
        account: Option<String>,
    },
    /// Open an app's own login in a terminal, for one of its accounts or, with
    /// none named, its own; or end the one that runs.
    SignIn {
        app: String,
        account: String,
    },
    EndSignIn,
    /// Take an account out of Weft: asked first, then done.
    RemoveAccount {
        app: String,
        account: String,
    },
    /// Leave the setting being typed as it was.
    DropSetting,
    /// Settings shows another of its sections.
    SettingsTab(SettingsTab),
    /// Each reader's model and effort opened in Settings › Eval, or folded.
    EachReader,
    /// What stops with projects' own settings was read: take them out.
    RetireProjects,
    /// Keep finished sessions' Custom picked: its field of days takes the
    /// keyboard.
    KeepCustom(Vec<String>),
    /// A switch in Settings turned: the machine's, through the daemon.
    Toggle(Setting),
    /// A setting's choices shown, or hidden again, by its key.
    OpenChoice(Vec<String>),
    /// Settings › Voice: a language's pack added or removed, by its id; the
    /// service tried, and its key removed.
    VoiceAdd(String),
    VoiceRemove(String),
    VoiceTest,
    VoiceNoKey,
    /// The step Settings shows, and the app its command is for.
    StepShown(Step),
    StepApp(String),
    /// A setting chosen; `None` takes it out.
    Choose {
        key: Vec<String>,
        value: Option<serde_json::Value>,
    },
    /// A setting typed: its field takes the keyboard.
    EditSetting(Vec<String>),
    /// The typed setting kept (Enter); empty takes it out.
    CommitSetting,
    /// How hard Eval's judges look: `quick`, `balanced` or `thorough`, which
    /// sets every judge's effort to `low`, `medium` or `high`.
    HowHard(String),
    /// Seal this Eval: the disposition bar opens.
    Seal {
        project: PathBuf,
        eval: String,
    },
    EvalView {
        project: PathBuf,
        eval: String,
    },
    /// The Eval view, with one of its items picked.
    EvalItem {
        project: PathBuf,
        eval: String,
        item: String,
    },
    /// Pick an item of the Eval view by its key, or open the picked one's
    /// `lines` or `reads`.
    EvalOpen(String),
    /// Put these words in the message field of the agent in front, quoted.
    Quote {
        project: PathBuf,
        words: String,
    },
    /// A judge of a running Eval, in front to be watched.
    WatchJudge {
        project: PathBuf,
        pane: u32,
    },
    /// Stop a running Eval, in the daemon's one dialog.
    StopEval {
        project: PathBuf,
        eval: String,
    },
    /// Back to the place this page was opened over, the same from every page:
    /// its ‹, its ✕, its Close and Escape. An Eval's item closes first.
    Back,
    Resume {
        project: PathBuf,
        harness: String,
        session: String,
    },
    SetupAll,
    SetupRun {
        target: String,
        account: String,
    },
    Locate(String),
    RemoteOn,
    RemoteOff,
    /// A tunnel picked, not yet used.
    RemotePick(String),
    RemoteUse,
    /// Look for the chosen tunnel's program again, the person having installed it.
    RemoteLook,
    /// A tunnel's installation guide, opened in the browser.
    OpenGuide(String),
    RemoteSignIn,
    RemoteCancel,
    /// Stop the tunnel and choose again.
    RemoteChangeTunnel,
    AskRemoveDevice {
        device: String,
        name: String,
    },
    RemoveDevice(String),
    /// Write the line a finding in the Eval dialog proposed into its file.
    SkipAdd {
        project: PathBuf,
        file: String,
        line: String,
    },
    /// A read that failed, sent again.
    TryAgain {
        project: PathBuf,
        then: crate::daemon::Then,
    },
}

/// The panes, their tabs and the message field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneAct {
    ToggleLayoutMenu(usize),
    /// A pane's side pane, by its group: what its agent has running.
    ToggleSide(usize),
    ShowSide(usize),
    /// Why its agent's terminal does not open now.
    ToggleTerminalWaits(usize),
    SplitRight(usize),
    SplitDown(usize),
    MoveTabNext(usize),
    JoinAll,
    Focus(usize),
    SelectTab {
        group: usize,
        tab: usize,
    },
    DropTab {
        group: usize,
        tab: usize,
        target: crate::panes_view::DropTarget,
    },
    CloseTab {
        group: usize,
        tab: usize,
    },
    /// A tab's right-click menu, at the pointer.
    TabMenu {
        group: usize,
        tab: usize,
    },
    /// Whether to end the agent, asked first.
    AskEnd {
        project: PathBuf,
        pane: u32,
    },
    /// Every tab of the pane but this one hidden.
    CloseOtherTabs {
        group: usize,
        tab: usize,
    },
    /// The tabs after this one hidden.
    CloseTabsRight {
        group: usize,
        tab: usize,
    },
    ToggleSteps {
        project: PathBuf,
        pane: u32,
        block: usize,
    },
    Older {
        project: PathBuf,
        pane: u32,
    },
    ToEnd {
        project: PathBuf,
        pane: u32,
    },
    SendMessage,
    /// Something for an agent that runs with no terminal.
    Session {
        project: PathBuf,
        pane: u32,
        act: SessionAct,
    },
    /// The `@` word in the message field, as this file.
    PickFile(String),
    /// The file list's next (`1`) or previous (`-1`) file.
    MoveFilePick(i32),
    /// The file list closed for the `@` word it is for.
    CloseFilePick,
    /// The system's file picker: each file picked is added to the message.
    AttachFile,
}

/// The one menu or list that is open: another opens in its place, and what a
/// person does elsewhere closes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Menu {
    /// The window's `☰`.
    Window,
    /// The bell's Notifications.
    Notices,
    /// A project's row's ⋯.
    Project(PathBuf),
    /// A pane's layout, by its group.
    Layout(usize),
    /// Why the terminal does not open now, by the pane's group.
    TerminalWaits(usize),
    /// A tab's right-click menu.
    Tab(crate::panes_view::TabMenu),
    Foot(FootMenu),
    /// Who reads an Eval, in its dialog.
    Reader(crate::eval_dialog::EvalMenu),
    /// The choices of a setting, by its dotted key.
    Choice(String),
}

impl Menu {
    /// Its layer.
    pub fn layer(&self) -> String {
        match self {
            Menu::Window => "menu popover".into(),
            Menu::Notices => "notifications".into(),
            Menu::Project(_) => "project menu".into(),
            Menu::Layout(_) => "layout menu".into(),
            Menu::TerminalWaits(_) => "terminal waits".into(),
            Menu::Tab(_) => "tab menu".into(),
            Menu::Foot(FootMenu::Ring) => "ring".into(),
            Menu::Foot(FootMenu::Model) => "model panel".into(),
            Menu::Foot(FootMenu::NoMic) => "no microphone".into(),
            Menu::Reader(_) => "pick list".into(),
            Menu::Choice(key) => format!("choices {key}"),
        }
    }
}

/// What opens over the foot of the agent in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootMenu {
    /// The model, its effort and what is used.
    Model,
    /// The steps' ring.
    Ring,
    /// Why the microphone hears nothing.
    NoMic,
}

/// What a session's conversation and its foot ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAct {
    /// One of the foot's lists opened, or closed again.
    Menu(FootMenu),
    Model(String),
    Effort(String),
    /// The step of the message in the field: picked, or taken off again.
    Step(Step),
    /// A file added to the message in the field, taken off again.
    TakeOff(u64),
    /// Speak the message, or stop: what was said is in the field.
    Speak,
    /// End the turn that runs.
    Stop,
    /// Stop one thing it has running, by its app's id of it.
    StopOne(String),
    /// A subagent's conversation in place of its agent's, by its id; none, the
    /// agent's own again.
    SubAgent(Option<String>),
    /// `send`, `edit` or `delete` a message its agent does not have.
    Message {
        id: String,
        act: &'static str,
    },
    /// Pick an option of one part of what it asks. Nothing is sent.
    Choose {
        part: usize,
        option: usize,
        many: bool,
    },
    /// Answer it as chosen, or open the terminal its app asks in.
    Proceed,
    /// Its app's own terminal, opened or closed.
    Terminal,
    Resume,
    End,
    /// The Eval dialog on what it did.
    Eval,
    StopEval(String),
    OpenEval(String),
}

/// A file an agent pointed at, and the viewer showing one, by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAct {
    /// A chip: the file in the viewer, or in the machine's own app where
    /// there is no viewer.
    Open {
        project: PathBuf,
        pane: u32,
        file: weft_core::files::Ref,
    },
    /// The viewer's file shown in the machine's file manager.
    Reveal(u64),
    Close(u64),
    /// The viewer's file read again as it is now.
    Refresh(u64),
    /// The divider dragged: the conversation's width beside a file.
    Width(u32),
    /// A message's chips past the first few shown, or folded again.
    Unfold {
        project: PathBuf,
        pane: u32,
        item: String,
    },
}

/// A team's screens: the team, the agent picked to make or change one, and
/// the panel beside a pane making one. The team they act on is the one open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAct {
    /// A team's row in the tree: its screen.
    Show {
        project: PathBuf,
        weave: String,
    },
    /// `+ New team` in a project: the agent that makes it, picked.
    New(PathBuf),
    /// The team open, changed: the agent that changes it, picked.
    Change,
    /// The draft open, made on in the session that made it, or a new one.
    Continue,
    /// The team open's coach: its screen, and a round started.
    Coach,
    /// One kind of what went wrong, each time it happened.
    Wrong(String),
    /// One of the coach's changes, by its card or its commit: its lines.
    Edits(String),
    /// One of the team's agents: its file.
    Agent {
        project: PathBuf,
        weave: String,
        agent: String,
    },
    /// The coach's proposal, by its card: let go, tried in a test round of
    /// the team, or saved.
    DropProposal(String),
    TestProposal(String),
    SaveProposal(String),
    /// One of the coach's changes, by its commit, undone.
    Undo(String),
    /// The work the team open is on ends, for its Resume; or only its test
    /// round.
    Stop,
    StopTest,
    /// A new work starts now.
    Start,
    /// An act of a NEEDS YOU row, by its id.
    Row {
        act: crate::team::RowAct,
        id: String,
    },
    /// One piece of the team's work, its own page; Resume on a held team, or
    /// on one stopped work; and an Eval of that work, asked.
    Work(String),
    Resume,
    ResumeWork(String),
    Eval(String),
    /// The older work, folded out or in.
    Earlier,
    /// The open row's field: closed, or its words sent.
    CloseRow,
    SendRow,
    /// The agent that makes or changes the team, by its harness.
    Pick(String),
    /// The agent picked, started to make or change the team.
    Make,
    /// What a making pane made, run for one round.
    Test {
        project: PathBuf,
        pane: u32,
    },
    /// What a making pane made, kept: a new team started, or the change taken.
    Save {
        project: PathBuf,
        pane: u32,
    },
    /// The draft open, taken away.
    Delete,
    /// The team open's Settings.
    Settings,
    /// One of the team open's settings, set the other way.
    Switch(TeamSetting),
    /// A team's agent in its rows or under its tree row: its pane, in front.
    OpenPane {
        project: PathBuf,
        pane: u32,
    },
}

/// One of a team's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamSetting {
    /// Its run's Eval starts on its own.
    AutoEval,
    /// Its coach changes it on its own.
    AutoCoach,
}

macro_rules! area {
    ($($t:ident => $v:ident),*) => {$(
        impl From<$t> for Action {
            fn from(a: $t) -> Action {
                Action::$v(a)
            }
        }
    )*};
}
area!(WindowAct => Window, TreeAct => Tree, BarAct => Bar, SheetAct => Sheet, PaneAct => Pane, FileAct => File, TeamAct => Team);
