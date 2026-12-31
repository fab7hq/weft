//! The windows a reader looks through, and what weakens the tests in them.

use super::*;

#[derive(Clone, Debug)]
pub struct Window {
    pub id: String,
    pub repo: String,
    pub path: String,
    pub class: String,
    pub text: String,
    pub changed: usize,
    pub cut: bool,
    pub old: u32,
    pub new: u32,
    /// Lines removed and added that are not moves, for integrity and classes.
    removed: Vec<(u32, String)>,
    pub(crate) added: Vec<(u32, String)>,
    moved_only: bool,
    test_region: bool,
    /// The items (as git names them in hunk headers) whose changes this
    /// window holds, in order.
    pub items: Vec<String>,
}

/// The item a hunk is in, as `git diff` names it after the second `@@`
/// (the function, type or section), or `<top>`.
pub(crate) fn hunk_item(header: &str) -> String {
    let rest = header.splitn(3, "@@").nth(2).unwrap_or("").trim();
    if rest.is_empty() { "<top>".to_string() } else { rest.to_string() }
}

/// The 1-based line of a file's `#[cfg(test)]`, if it has one.
pub(super) fn test_start(text: Option<&str>) -> Option<u32> {
    let text = text?;
    text.lines().position(|l| l.contains("#[cfg(test)]")).map(|i| i as u32 + 1)
}

pub(super) fn is_boundary(text: &str) -> bool {
    matches!(
        text.trim(),
        "" | "}" | "};" | "}," | "]" | "]," | ")" | ");" | "});" | "})" | "end" | "fi" | "done"
    )
}

pub(super) fn is_test_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.split('/').any(|seg| matches!(seg, "tests" | "test" | "__tests__" | "spec" | "specs"))
        || name == "tests.rs"
        || name.starts_with("test_")
        || name.contains("_test.")
        || name.contains(".test.")
        || name.contains(".spec.")
        || name.ends_with("_spec.rb")
}

pub(super) fn window_id(path: &str, old: u32, new: u32, text: &str) -> String {
    let h = digest::sha256_bytes(format!("{path}\0{old}\0{new}\0{text}").as_bytes());
    format!("w_{}", &h[..12])
}

pub(super) struct Builder {
    pub(super) repo: String,
    pub(super) path: String,
    pub(super) text: String,
    pub(super) changed: usize,
    pub(super) old: u32,
    pub(super) new: u32,
    pub(super) last_move: Option<usize>,
    pub(super) removed: Vec<(u32, String)>,
    pub(super) added: Vec<(u32, String)>,
    pub(super) moved_only: bool,
    pub(super) test_region: bool,
    pub(super) items: Vec<String>,
}

impl Builder {
    pub(super) fn new(f: &FileDiff, old: u32, new: u32, test_region: bool) -> Self {
        Builder {
            repo: f.repo.clone(),
            path: f.path.clone(),
            text: format!("--- {}\n", f.path),
            changed: 0,
            old,
            new,
            last_move: None,
            removed: Vec::new(),
            added: Vec::new(),
            moved_only: true,
            test_region,
            items: Vec::new(),
        }
    }

    pub(super) fn item(&mut self, item: &str) {
        if self.items.last().map(String::as_str) != Some(item) {
            self.items.push(item.to_string());
        }
    }

    pub(super) fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }

    pub(super) fn finish(self, cut: bool) -> Option<Window> {
        if self.changed == 0 {
            return None;
        }
        Some(Window {
            id: window_id(&self.path, self.old, self.new, &self.text),
            repo: self.repo,
            path: self.path,
            class: String::new(),
            text: self.text,
            changed: self.changed,
            cut,
            old: self.old,
            new: self.new,
            removed: self.removed,
            added: self.added,
            moved_only: self.moved_only,
            test_region: self.test_region,
            items: self.items,
        })
    }
}

pub(super) fn move_line(m: &Move, tag: u8) -> String {
    if tag == b'-' {
        format!("~ moved {} lines to {}:{}", m.lines, m.to_path, m.to_line)
    } else {
        format!("~ moved {} lines from {}:{}", m.lines, m.from_path, m.from_line)
    }
}

/// Cut one file's changes into windows of about `WINDOW_CHANGED` changed
/// lines, closing at a blank line or a closing bracket, never over `BUDGET`.
pub(super) fn file_windows(f: &FileDiff, moves: &[Move]) -> Vec<Window> {
    let mut out = Vec::new();
    let single = |text: String| {
        let mut b = Builder::new(f, 0, 0, false);
        b.push(&text);
        b.changed = 1;
        b.finish(false)
    };
    if f.binary {
        out.extend(single(format!("~ binary file {}", f.status)));
        return out;
    }
    if f.hunks.is_empty() {
        if let Some(from) = &f.renamed_from {
            out.extend(single(format!("~ renamed from {from}, content unchanged")));
        }
        return out;
    }
    let mut test_region = is_test_path(&f.path);
    let mut cur: Option<Builder> = None;
    for h in &f.hunks {
        if let Some(b) = cur.as_mut() {
            b.push(&h.header);
            b.last_move = None;
        }
        for l in &h.lines {
            let (old_from, new_from) = f.test_from;
            let past = |from: Option<u32>, at: u32| from.is_some_and(|n| at >= n);
            if l.text.contains("#[cfg(test)]")
                || (l.tag == b'-' && past(old_from, l.old))
                || (l.tag != b'-' && past(new_from, l.new))
            {
                test_region = true;
            }
            let b = cur.get_or_insert_with(|| {
                let mut b = Builder::new(f, l.old, l.new, test_region);
                b.push(&format!("@@ -{} +{} @@", l.old, l.new));
                b
            });
            // What this line adds to the window, before it is added.
            let mut rendered = match (l.tag, l.moved) {
                (b' ', _) => format!(" {}", l.text),
                (tag, Some(m)) if b.last_move != Some(m) => move_line(&moves[m], tag),
                (_, Some(_)) => continue,
                (tag, None) => format!("{}{}", tag as char, l.text),
            };
            if b.text.len() + rendered.len() + 1 > BUDGET && b.changed > 0 {
                out.extend(cur.take().expect("a window").finish(true));
                let mut nb = Builder::new(f, l.old, l.new, test_region);
                nb.push(&format!("@@ -{} +{} @@", l.old, l.new));
                cur = Some(nb);
            }
            let b = cur.as_mut().expect("a window");
            if l.tag != b' ' {
                b.item(
                    if l.item.is_empty() { hunk_item(&h.header) } else { l.item.clone() }.as_str(),
                );
            }
            let mut cut = false;
            let room = BUDGET.saturating_sub(b.text.len() + 1);
            if rendered.len() > room {
                let mut end = room;
                while !rendered.is_char_boundary(end) {
                    end -= 1;
                }
                rendered.truncate(end);
                cut = true;
            }
            b.push(&rendered);
            match (l.tag, l.moved) {
                (b' ', _) => {}
                (_, Some(m)) => {
                    b.last_move = Some(m);
                    b.changed += 1;
                }
                (tag, None) => {
                    b.last_move = None;
                    b.changed += 1;
                    b.moved_only = false;
                    if tag == b'-' {
                        b.removed.push((l.old, l.text.clone()));
                    } else {
                        b.added.push((l.new, l.text.clone()));
                    }
                }
            }
            if l.moved.is_none() {
                b.last_move = None;
            }
            if cut || (b.changed >= WINDOW_CHANGED && l.moved.is_none() && is_boundary(&l.text)) {
                out.extend(cur.take().expect("a window").finish(cut));
            }
        }
    }
    if let Some(b) = cur.take() {
        out.extend(b.finish(false));
    }
    out
}

pub(super) fn classify(w: &mut Window, lock: bool, generated: bool, binary: bool) {
    let whitespace = !w.moved_only && {
        let squashed = |v: &[(u32, String)]| {
            let mut s: Vec<String> = v
                .iter()
                .map(|(_, t)| t.chars().filter(|c| !c.is_whitespace()).collect::<String>())
                .collect();
            s.sort();
            s
        };
        squashed(&w.removed) == squashed(&w.added)
    };
    w.class = if lock {
        "lock"
    } else if generated {
        "generated"
    } else if binary {
        "binary"
    } else if whitespace {
        "whitespace"
    } else if w.moved_only {
        "moved"
    } else if w.test_region || is_test_path(&w.path) {
        "test"
    } else {
        "code"
    }
    .to_string();
}

/// The name a line declares as a test, if it does: `fn name(` under
/// `#[test]`, `it("name"`, `test("name"`, `def test_name(`, `func TestName(`.
pub(super) fn test_name(prev: Option<&str>, line: &str) -> Option<String> {
    let t = line.trim();
    let ident = |s: &str| -> String {
        s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
    };
    if prev.is_some_and(|p| p.trim().starts_with("#[") && p.contains("test")) {
        let after = t.strip_prefix("pub ").unwrap_or(t);
        let after = after.strip_prefix("async ").unwrap_or(after);
        if let Some(rest) = after.strip_prefix("fn ") {
            return Some(ident(rest)).filter(|n| !n.is_empty());
        }
    }
    if let Some(rest) = t.strip_prefix("def test_") {
        return Some(format!("test_{}", ident(rest)));
    }
    if let Some(rest) = t.strip_prefix("func Test") {
        return Some(format!("Test{}", ident(rest)));
    }
    for opener in ["it(", "test(", "it.only(", "test.only("] {
        if let Some(rest) = t.strip_prefix(opener) {
            let q = rest.chars().next()?;
            if matches!(q, '"' | '\'' | '`') {
                return rest[1..].split(q).next().map(str::to_string);
            }
        }
    }
    None
}

pub(super) fn is_assert(text: &str) -> bool {
    let t = text.trim_start();
    t.contains("assert") || t.contains("expect(") || t.starts_with("should")
}

/// Tests taken away and asserts removed, not moved: the change a test suite
/// cannot see in itself.
pub(super) fn integrity(windows: &[Window]) -> Vec<Value> {
    let declared = |pick: &dyn Fn(&Window) -> &Vec<(u32, String)>| {
        let mut out: Vec<(String, usize, u32, String)> = Vec::new();
        for (wi, w) in windows.iter().enumerate() {
            let lines = pick(w);
            for (i, (n, text)) in lines.iter().enumerate() {
                let prev = if i > 0 { Some(lines[i - 1].1.as_str()) } else { None };
                if let Some(name) = test_name(prev, text) {
                    out.push((name, wi, *n, text.clone()));
                }
            }
        }
        out
    };
    let removed = declared(&|w| &w.removed);
    let added: BTreeSet<String> = declared(&|w| &w.added).into_iter().map(|d| d.0).collect();
    let mut findings = Vec::new();
    for (name, wi, line, text) in removed {
        if !added.contains(&name) {
            let w = &windows[wi];
            findings.push(json!({"kind": "test_removed", "window": w.id, "path": w.path,
                                 "line": line, "name": name, "text": text.trim()}));
        }
    }
    for w in windows.iter().filter(|w| w.class == "test") {
        let gone: Vec<&(u32, String)> = w.removed.iter().filter(|(_, t)| is_assert(t)).collect();
        let came = w.added.iter().filter(|(_, t)| is_assert(t)).count();
        if gone.len() > came {
            let (line, text) = gone[0];
            let texts: Vec<&str> = gone.iter().map(|(_, t)| t.trim()).collect();
            findings.push(json!({"kind": "assert_removed", "window": w.id, "path": w.path,
                                 "line": line, "removed": gone.len(), "added": came,
                                 "text": text.trim(), "texts": texts}));
        }
    }
    findings
}
