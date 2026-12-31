//! The person's accounts of each agent app. One account is one folder in
//! which the app keeps its sign-in, its settings and its sessions: the app's
//! own folder, or one that Weft made for it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::words::word;

/// The account in the app's own folder, which it uses outside Weft too.
pub const OWN: &str = "own";

/// How long an account's name may be.
const LONGEST: usize = 40;

/// Who is signed in, by the app's own answer. An account by a key has none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// One email may be in several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

impl Who {
    /// Known to be the same person in the same organisation.
    fn is(&self, other: &Who) -> bool {
        let email = |w: &Who| w.email.as_ref().map(|e| e.to_lowercase());
        self.email.is_some() && email(self) == email(other) && self.org == other.org
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    #[serde(default, flatten)]
    pub who: Who,
    /// Taken out of Weft. Its folder and all in it stay.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// An account, as an agent and a session say which one they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

/// An app's name with the account's, as an agent of it is called.
pub fn called(app: &str, account: Option<&Named>) -> String {
    account.map_or_else(|| app.to_string(), |a| format!("{app} {}", a.name))
}

/// The account used last, by project and app.
pub type Last = BTreeMap<String, BTreeMap<String, String>>;

impl Account {
    fn own() -> Self {
        Account {
            id: OWN.into(),
            name: word("accounts.first").into(),
            who: Who::default(),
            removed: false,
        }
    }
}

/// All that Weft keeps of them, on this machine alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounts {
    /// Each app's, in the order they were added.
    #[serde(default)]
    apps: BTreeMap<String, Vec<Account>>,
    /// The sessions of an account other than [`OWN`].
    #[serde(default)]
    sessions: BTreeMap<String, String>,
    /// The one a person last started, by project and app.
    #[serde(default)]
    last: Last,
}

/// Why a name is refused, by its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Name,
    Taken,
}

impl Accounts {
    /// Those a person can use of `app`. One that Weft knows nothing of yet has
    /// its own.
    pub fn of(&self, app: &str) -> Vec<Account> {
        match self.apps.get(app) {
            Some(all) => all.iter().filter(|a| !a.removed).cloned().collect(),
            None => vec![Account::own()],
        }
    }

    pub fn find(&self, app: &str, id: &str) -> Option<Account> {
        self.of(app).into_iter().find(|a| a.id == id)
    }

    /// What a new agent of `app` in `project` takes when nobody says: the one
    /// used last there, else the first.
    pub fn pick(&self, project: &str, app: &str) -> Option<String> {
        let last = self.last.get(project).and_then(|p| p.get(app));
        let last = last.and_then(|id| self.find(app, id));
        last.or_else(|| self.of(app).into_iter().next()).map(|a| a.id)
    }

    pub fn used(&mut self, project: &str, app: &str, id: &str) {
        self.last.entry(project.into()).or_default().insert(app.into(), id.into());
    }

    /// The account a session is in.
    pub fn session(&self, session: &str) -> &str {
        self.sessions.get(session).map_or(OWN, String::as_str)
    }

    pub fn has_session(&mut self, session: &str, id: &str) {
        if self.session(session) != id {
            self.sessions.insert(session.into(), id.into());
        }
    }

    /// The sessions of an account other than [`OWN`]: its app, its id, and the
    /// session.
    pub fn sessions(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let app = |id: &str| {
            let mut apps = self.apps.iter();
            apps.find(|(_, all)| all.iter().any(|a| a.id == id)).map(|(app, _)| app.as_str())
        };
        self.sessions.iter().filter_map(move |(s, id)| Some((app(id)?, id.as_str(), s.as_str())))
    }

    /// Whether this is an account of `app`, in Weft or taken out.
    pub fn knows(&self, app: &str, id: &str) -> bool {
        self.apps.get(app).into_iter().flatten().any(|a| a.id == id)
    }

    /// Whether `app`'s account of this id was taken out of Weft.
    pub fn removed(&self, app: &str, id: &str) -> bool {
        self.apps.get(app).into_iter().flatten().any(|a| a.id == id && a.removed)
    }

    /// Someone is signed in to an account: who, when the app says it. Its own
    /// folder's is an account from the first time someone is.
    pub fn signed_in(&mut self, app: &str, id: &str, who: Option<&Who>) {
        let all = self.apps.entry(app.into()).or_default();
        match all.iter_mut().find(|a| a.id == id) {
            // A key says no email: what it said before is no longer so.
            Some(a) if !a.removed => a.who = who.unwrap_or(&a.who).clone(),
            None if id == OWN => {
                let who = who.cloned().unwrap_or_default();
                all.insert(0, Account { who, ..Account::own() });
            }
            _ => {}
        }
    }

    /// Whether `app` keeps nobody's account in its own folder, as far as Weft
    /// was ever told.
    pub fn own_unknown(&self, app: &str) -> bool {
        !self.apps.get(app).is_some_and(|all| all.iter().any(|a| a.id == OWN))
    }

    /// `name` as an account of `app` may be called: not empty, not another's.
    pub fn name(&self, app: &str, id: &str, name: &str) -> Result<String, Refused> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || name.chars().count() > LONGEST || name.chars().any(char::is_control) {
            return Err(Refused::Name);
        }
        let same = |a: &Account| a.id != id && a.name.to_lowercase() == name.to_lowercase();
        if self.of(app).iter().any(same) { Err(Refused::Taken) } else { Ok(name) }
    }

    /// Someone signed in to a new account in the folder `id`. Its id from now
    /// on: another when Weft knows that person already, in Weft or taken out.
    pub fn joined(&mut self, app: &str, id: &str, name: &str, who: Who) -> String {
        let all = self.apps.entry(app.into()).or_default();
        if let Some(a) = all.iter_mut().find(|a| a.who.is(&who)) {
            if a.removed {
                (a.removed, a.name) = (false, name.into());
            }
            return a.id.clone();
        }
        // What was in this folder before was another's.
        all.retain(|a| a.id != id);
        all.push(Account { id: id.into(), name: name.into(), who, removed: false });
        id.into()
    }

    /// Whether it was there to rename.
    pub fn rename(&mut self, app: &str, id: &str, name: &str) -> bool {
        self.change(app, id, |a| a.name = name.into())
    }

    /// Take it out of Weft: nothing of it is deleted.
    pub fn remove(&mut self, app: &str, id: &str) -> bool {
        self.change(app, id, |a| a.removed = true)
    }

    fn change(&mut self, app: &str, id: &str, how: impl FnOnce(&mut Account)) -> bool {
        let all = self.apps.entry(app.into()).or_insert_with(|| vec![Account::own()]);
        let found = all.iter_mut().find(|a| a.id == id && !a.removed);
        found.map(how).is_some()
    }

    /// It as it is shown beside the app's name, when that has more than one.
    pub fn shown(&self, app: &str, id: &str) -> Option<Named> {
        let all = self.of(app);
        let of = |a: Account| Named { id: a.id, name: a.name };
        (all.len() > 1).then(|| all.into_iter().find(|a| a.id == id).map(of))?
    }

    /// The account of `app` that is meant when none is named: its own, or the
    /// only one there is.
    pub fn meant(&self, app: &str) -> Option<String> {
        let all = self.of(app);
        let own = all.iter().find(|a| a.id == OWN);
        own.or(all.first().filter(|_| all.len() == 1)).map(|a| a.id.clone())
    }

    /// The one used last of each app, by project.
    pub fn last(&self) -> &Last {
        &self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(email: &str, org: Option<&str>) -> Who {
        Who { email: Some(email.into()), org: org.map(String::from) }
    }

    fn ids(a: &Accounts) -> Vec<String> {
        a.of("app").into_iter().map(|a| a.id).collect()
    }

    #[test]
    fn an_app_has_its_own_account_until_weft_knows_better() {
        let mut a = Accounts::default();
        assert_eq!(ids(&a), [OWN]);
        assert_eq!(a.shown("app", OWN), None, "one alone is not named");
        assert_eq!(a.pick("/p", "app").as_deref(), Some(OWN));
        assert_eq!(a.meant("app").as_deref(), Some(OWN));
        assert!(a.own_unknown("app"));
        // Another was added before anyone signed in to the app's own folder.
        assert_eq!(a.joined("app", "x", "Work", who("a@b.c", None)), "x");
        assert_eq!(ids(&a), ["x"]);
        assert_eq!(a.meant("app").as_deref(), Some("x"), "the only one");
        a.signed_in("app", OWN, Some(&who("me@home.c", None)));
        assert_eq!(ids(&a), [OWN, "x"]);
        assert_eq!(a.shown("app", "x").unwrap().name, "Work");
        assert_eq!(a.meant("app").as_deref(), Some(OWN));
    }

    #[test]
    fn a_removed_account_comes_back_when_the_same_person_signs_in() {
        let mut a = Accounts::default();
        a.signed_in("app", OWN, Some(&who("me@home.c", None)));
        a.joined("app", "x", "Work", who("Ada@studio.c", Some("one")));
        a.has_session("s1", "x");
        assert!(a.remove("app", "x"));
        assert_eq!(ids(&a), [OWN]);
        assert!(a.removed("app", a.session("s1")));
        // Another organisation is another account.
        assert_eq!(a.joined("app", "y", "Else", who("ada@studio.c", Some("two"))), "y");
        assert_eq!(a.joined("app", "z", "Studio", who("ada@studio.c", Some("one"))), "x");
        assert_eq!(a.find("app", "x").unwrap().name, "Studio");
        assert!(!a.removed("app", a.session("s1")), "its sessions are back");
        // The first one too.
        assert!(a.remove("app", OWN));
        assert_eq!(a.joined("app", "w", "Home", who("me@home.c", None)), OWN);
        // One that is there already keeps its name, and there is no second.
        assert_eq!(a.joined("app", "v", "Twice", who("me@home.c", None)), OWN);
        assert_eq!(a.find("app", OWN).unwrap().name, "Home");
        assert_eq!(ids(&a), [OWN, "x", "y"]);
    }

    #[test]
    fn an_app_with_none_left_has_none_whoever_uses_it_outside_weft() {
        let mut a = Accounts::default();
        assert!(a.remove("app", OWN), "even one it was told nothing of");
        assert!(!a.remove("app", OWN));
        a.signed_in("app", OWN, Some(&who("me@home.c", None)));
        assert_eq!(ids(&a), [] as [&str; 0]);
        assert_eq!(a.pick("/p", "app"), None);
    }

    #[test]
    fn an_account_by_a_key_is_never_taken_for_another() {
        let mut a = Accounts::default();
        a.joined("app", "x", "Key", Who::default());
        a.remove("app", "x");
        assert_eq!(a.joined("app", "y", "Key", Who::default()), "y");
        assert_eq!(ids(&a), ["y"]);
    }

    #[test]
    fn a_project_goes_on_with_the_one_used_last_there() {
        let mut a = Accounts::default();
        a.signed_in("app", OWN, None);
        a.joined("app", "x", "Work", who("a@b.c", None));
        a.used("/p", "app", "x");
        assert_eq!(a.pick("/p", "app").as_deref(), Some("x"));
        assert_eq!(a.pick("/q", "app").as_deref(), Some(OWN));
        a.remove("app", "x");
        assert_eq!(a.pick("/p", "app").as_deref(), Some(OWN));
    }

    #[test]
    fn a_name_is_said_once_for_each_app() {
        let mut a = Accounts::default();
        a.joined("app", "x", "Work", who("a@b.c", None));
        assert_eq!(a.name("app", "y", " work "), Err(Refused::Taken));
        assert_eq!(a.name("app", "x", " My  Work "), Ok("My Work".into()));
        assert_eq!(a.name("other", "y", "Work"), Ok("Work".into()));
        assert_eq!(a.name("app", "y", "  "), Err(Refused::Name));
        assert_eq!(a.name("app", "y", &"a".repeat(41)), Err(Refused::Name));
        assert!(a.rename("app", "x", "Studio"));
        assert!(!a.rename("app", "nobody", "Studio"));
    }

    #[test]
    fn what_is_kept_reads_back() {
        let mut a = Accounts::default();
        a.joined("app", "x", "Work", who("a@b.c", Some("o")));
        a.has_session("s1", "x");
        a.has_session("s2", OWN);
        a.used("/p", "app", "x");
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Accounts>(&text).unwrap(), a);
        assert!(!text.contains("s2"), "the app's own needs no note");
    }
}
