//! Files an Eval should skip: what RingFrame's read check found that git
//! could be told to leave out, with the one line that does it, and what an
//! opened Eval counted and did not read.

use serde::{Deserialize, Serialize};

/// A line for `.gitignore` or `.gitattributes`, at the project's root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    /// `.gitignore` or `.gitattributes`.
    pub file: String,
    /// The line, without its newline.
    pub line: String,
}

/// Something the readers would read that git could be told to skip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// `untracked_bulk`, `data_bulk`, `committed_media`, `committed_build`, `large_text` or
    /// `sub_repo`.
    pub kind: String,
    /// The folder (with a trailing `/`) or file, from the project's root.
    pub path: String,
    /// How many files it holds; for a nested repository, how many have
    /// uncommitted changes.
    pub files: usize,
    /// The text the readers would read of it, at least.
    #[serde(default)]
    pub bytes: u64,
    /// For a nested repository, its commits since the work began.
    #[serde(default)]
    pub commits: usize,
    /// Its files by extension, the most first: `[["json", 13708]]`.
    #[serde(default)]
    pub kinds_of_files: Vec<(String, usize)>,
    /// None when no line keeps it out without hiding something a person
    /// wrote, or when nothing written would help (a nested repository).
    #[serde(default)]
    pub fix: Option<Fix>,
    /// Its line was written while the dialog it is shown in was open: it is
    /// no longer read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
}

impl Finding {
    /// Shown in the project's settings: a nested repository is said only
    /// in an Eval whose work it holds changes for.
    pub fn in_settings(&self) -> bool {
        self.kind != "sub_repo"
    }
}

/// Files an Eval counted and did not read, of one kind, in one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotRead {
    /// `generated`, `vendored`, `binary` or `lock`.
    pub kind: String,
    /// The deepest folder that holds them all, with a trailing `/`; the file
    /// itself when it is one; empty for several at the top.
    pub folder: String,
    pub files: usize,
}

/// What Weft types into a work's agent when the person picks "Handle with
/// the Eval": why the Eval's change is large, what the read check found in
/// it, and what the agent may write. `files` is how many files the Eval
/// would read; `folder` and `folder_files`, where most of them are.
pub fn mark_prompt(files: u64, folder: Option<(&str, u64)>, findings: &[Finding]) -> String {
    let n = |n: u64| crate::words::count(n as usize);
    let files_of = |k: u64| match k {
        1 => "1 file".to_string(),
        k => format!("{} files", n(k)),
    };
    let mut out = format!("Weft's Eval of this work would read {}", files_of(files));
    if let Some((folder, in_it)) = folder.filter(|(f, _)| !f.is_empty()) {
        out += &format!(", most of them in {folder} ({})", files_of(in_it));
    }
    out += ". Before it reads, mark what is data or output, so the Eval counts those files \
        and does not read them:\n\
        - data committed on purpose (records, fixtures, evidence, generated files): a line in \
        .gitattributes at the project's root marking it linguist-generated=true;\n\
        - output nobody should commit (build output, logs, caches, run results): a line in \
        .gitignore at the project's root.\n\
        Never mark code, docs or config a person writes or reviews. Change only those two \
        files, and do not commit.\n";
    let found: Vec<&Finding> = findings.iter().filter(|f| f.kind != "sub_repo").collect();
    if !found.is_empty() {
        out += "\nWhat Weft found:\n";
        for f in found {
            out += &format!("- {}: {}", f.path, files_of(f.files as u64));
            if f.kind == "untracked_bulk" {
                out += " Git does not track";
            }
            let kinds: Vec<String> = f
                .kinds_of_files
                .iter()
                .take(3)
                .map(|(k, c)| format!("{k} {}", n(*c as u64)))
                .collect();
            if !kinds.is_empty() {
                out += &format!(" ({})", kinds.join(", "));
            }
            if let Some(fix) = &f.fix {
                out += &format!("; Weft would write `{}` in {}", fix.line, fix.file);
            }
            out += "\n";
        }
    }
    out += "\nCheck each against what you know of this work, then end your turn with the lines \
        you wrote.";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_prompt_says_each_finding_and_the_rule() {
        let data = Finding {
            kind: "data_bulk".into(),
            path: "research/evidence/".into(),
            files: 13708,
            bytes: 0,
            commits: 0,
            kinds_of_files: vec![("json".into(), 13708)],
            fix: Some(Fix {
                file: ".gitattributes".into(),
                line: "research/evidence/** linguist-generated=true".into(),
            }),
            added: false,
        };
        let reports = Finding {
            kind: "untracked_bulk".into(),
            path: "reports/".into(),
            files: 43,
            kinds_of_files: vec![("md".into(), 40), ("html".into(), 3)],
            fix: None,
            ..data.clone()
        };
        let sub = Finding { kind: "sub_repo".into(), path: "homepage/".into(), ..reports.clone() };
        let said = mark_prompt(13852, Some(("research/evidence/", 13708)), &[data, reports, sub]);
        for part in [
            "would read 13,852 files, most of them in research/evidence/ (13,708 files)",
            "linguist-generated=true",
            ".gitignore at the project's root",
            "Never mark code, docs or config",
            "do not commit",
            "- research/evidence/: 13,708 files (json 13,708); Weft would write \
             `research/evidence/** linguist-generated=true` in .gitattributes",
            "- reports/: 43 files Git does not track (md 40, html 3)",
        ] {
            assert!(said.contains(part), "{part:?} not in:\n{said}");
        }
        assert!(!said.contains("homepage/"), "a nested repository has nothing to write");
        let bare = mark_prompt(52, None, &[]);
        assert!(!bare.contains("most of them") && !bare.contains("What Weft found"), "{bare}");
    }

    #[test]
    fn a_finding_reads_as_the_daemon_writes_it() {
        let wire = serde_json::json!({
            "kind": "data_bulk", "path": "research/evidence/", "files": 13708, "bytes": 52000000,
            "commits": 0, "kinds_of_files": [["json", 13708]],
            "fix": {"file": ".gitattributes", "line": "research/evidence/** linguist-generated=true"},
        });
        let f: Finding = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(f.kinds_of_files, [("json".to_string(), 13708)]);
        assert!(!f.added && f.in_settings());
        assert_eq!(serde_json::to_value(&f).unwrap(), wire, "added is said only when true");
        let sub = Finding { kind: "sub_repo".into(), fix: None, ..f };
        assert!(!sub.in_settings());
    }
}
