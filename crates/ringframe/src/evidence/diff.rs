//! A patch read into lines, and the blocks that only moved.

use super::*;

/// A moved block is at least this many lines and this many non-space
/// characters; shorter runs repeat by chance (`}`, `Ok(())`).
pub(super) const MOVE_MIN_LINES: usize = 3;

pub(super) const MOVE_MIN_CHARS: usize = 40;

/// A line starts a move only with this many non-space characters.
pub(super) const ANCHOR_MIN_CHARS: usize = 4;

/// A key is rare when it is in at most this share of the windows judges read.
pub(super) const RARE_SHARE: f64 = 0.02;

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub(crate) tag: u8,
    pub(crate) text: String,
    pub(crate) old: u32,
    pub(crate) new: u32,
    /// The move this line belongs to, by index into the move list.
    pub(crate) moved: Option<usize>,
    /// The item a changed line is in, as `git diff -U0` names it (with no
    /// context, git looks for the header just above the changed line, not
    /// above a context line that may be the item's own header).
    pub(crate) item: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Hunk {
    pub(crate) header: String,
    pub(crate) lines: Vec<Line>,
}

#[derive(Clone, Debug)]
pub(crate) struct FileDiff {
    pub(crate) repo: String,
    /// `<repo>/<path>`, or the path alone in the workspace's own repository.
    pub(crate) path: String,
    pub(crate) status: &'static str,
    pub(crate) binary: bool,
    pub(crate) renamed_from: Option<String>,
    pub(crate) hunks: Vec<Hunk>,
    /// Where the file's test module starts, on each side (`#[cfg(test)]`),
    /// read from the file itself: the marker is seldom inside a hunk.
    pub(crate) test_from: (Option<u32>, Option<u32>),
}

#[derive(Clone, Debug)]
pub(crate) struct Move {
    pub(crate) from_path: String,
    pub(crate) from_line: u32,
    pub(crate) to_path: String,
    pub(crate) to_line: u32,
    pub(crate) lines: usize,
}

pub(super) fn prefixed(repo: &str, path: &str) -> String {
    if repo == "." { path.to_string() } else { format!("{repo}/{path}") }
}

pub(super) fn hunk_starts(header: &str) -> (u32, u32) {
    // "@@ -a[,b] +c[,d] @@ …"
    let mut old = 0;
    let mut new = 0;
    for part in header.split_whitespace().skip(1).take(2) {
        let n = part[1..].split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if part.starts_with('-') {
            old = n;
        } else if part.starts_with('+') {
            new = n;
        }
    }
    (old, new)
}

/// A unified diff as Git prints it with `--no-color`, one entry per file.
pub(super) fn parse(patch: &str, repo: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut cur: Option<FileDiff> = None;
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    for raw in patch.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(f) = cur.take() {
                files.push(f);
            }
            let b = rest.rsplit_once(" b/").map_or(rest, |(_, b)| b);
            cur = Some(FileDiff {
                repo: repo.to_string(),
                path: prefixed(repo, b),
                status: "modified",
                binary: false,
                renamed_from: None,
                hunks: Vec::new(),
                test_from: (None, None),
            });
            in_hunk = false;
            continue;
        }
        let Some(f) = cur.as_mut() else { continue };
        if !in_hunk || line.starts_with("@@ ") {
            // Git ends a path that holds a space with a tab.
            let line =
                if line.starts_with(['+', '-']) { line.trim_end_matches('\t') } else { line };
            if line.starts_with("new file mode") {
                f.status = "added";
            } else if line.starts_with("deleted file mode") {
                f.status = "deleted";
            } else if let Some(p) = line.strip_prefix("rename from ") {
                f.status = "renamed";
                f.renamed_from = Some(prefixed(repo, p));
            } else if let Some(p) = line.strip_prefix("rename to ") {
                f.path = prefixed(repo, p);
            } else if let Some(p) = line.strip_prefix("+++ b/") {
                f.path = prefixed(repo, p);
            } else if line.starts_with("--- a/") && f.status == "deleted" {
                f.path = prefixed(repo, &line[6..]);
            } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                f.binary = true;
            } else if line.starts_with("@@ ") {
                (old, new) = hunk_starts(line);
                f.hunks.push(Hunk { header: line.to_string(), lines: Vec::new() });
                in_hunk = true;
            }
            continue;
        }
        let Some(tag) = line.bytes().next() else {
            continue;
        };
        let hunk = f.hunks.last_mut().expect("in a hunk");
        match tag {
            b' ' | b'+' | b'-' => {
                hunk.lines.push(Line {
                    tag,
                    text: line[1..].to_string(),
                    old,
                    new,
                    moved: None,
                    item: String::new(),
                });
                if tag != b'+' {
                    old += 1;
                }
                if tag != b'-' {
                    new += 1;
                }
            }
            b'\\' => {}
            _ => in_hunk = false,
        }
    }
    if let Some(f) = cur.take() {
        files.push(f);
    }
    files
}

pub(super) fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn solid(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// Mark every block of removed lines that reappears, indentation aside, as a
/// block of added lines somewhere in the change. Such a block is shown once,
/// as one line, on each side.
pub(super) fn detect_moves(files: &mut [FileDiff]) -> Vec<Move> {
    type Pos = (usize, usize, usize);
    // Runs of consecutive lines of one kind, as positions.
    let runs = |files: &[FileDiff], tag: u8| -> Vec<Vec<Pos>> {
        let mut out = Vec::new();
        for (fi, f) in files.iter().enumerate() {
            for (hi, h) in f.hunks.iter().enumerate() {
                let mut run = Vec::new();
                for (li, l) in h.lines.iter().enumerate() {
                    if l.tag == tag {
                        run.push((fi, hi, li));
                    } else if !run.is_empty() {
                        out.push(std::mem::take(&mut run));
                    }
                }
                if !run.is_empty() {
                    out.push(run);
                }
            }
        }
        out
    };
    let removed = runs(files, b'-');
    let added = runs(files, b'+');
    let norm = |files: &[FileDiff], p: Pos| squash(&files[p.0].hunks[p.1].lines[p.2].text);
    let mut index: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (ri, run) in added.iter().enumerate() {
        for (k, &p) in run.iter().enumerate() {
            let t = norm(files, p);
            if solid(&t) >= ANCHOR_MIN_CHARS {
                let slot = index.entry(t).or_default();
                if slot.len() < 64 {
                    slot.push((ri, k));
                }
            }
        }
    }
    let mut used_added: BTreeSet<Pos> = BTreeSet::new();
    let mut moves = Vec::new();
    for run in &removed {
        let mut i = 0;
        while i < run.len() {
            let t = norm(files, run[i]);
            let mut best: Option<(usize, usize, usize)> = None;
            for &(ri, k) in index.get(&t).into_iter().flatten() {
                let target = &added[ri];
                let mut n = 0;
                while i + n < run.len()
                    && k + n < target.len()
                    && !used_added.contains(&target[k + n])
                    && norm(files, run[i + n]) == norm(files, target[k + n])
                {
                    n += 1;
                }
                if best.is_none_or(|(_, _, m)| n > m) {
                    best = Some((ri, k, n));
                }
            }
            let Some((ri, k, n)) = best else {
                i += 1;
                continue;
            };
            let chars: usize = (0..n).map(|j| solid(&norm(files, run[i + j]))).sum();
            if n < MOVE_MIN_LINES || chars < MOVE_MIN_CHARS {
                i += 1;
                continue;
            }
            let from = run[i];
            let to = added[ri][k];
            let m = moves.len();
            moves.push(Move {
                from_path: files[from.0].path.clone(),
                from_line: files[from.0].hunks[from.1].lines[from.2].old,
                to_path: files[to.0].path.clone(),
                to_line: files[to.0].hunks[to.1].lines[to.2].new,
                lines: n,
            });
            for j in 0..n {
                let (a, b) = (run[i + j], added[ri][k + j]);
                files[a.0].hunks[a.1].lines[a.2].moved = Some(m);
                files[b.0].hunks[b.1].lines[b.2].moved = Some(m);
                used_added.insert(b);
            }
            i += n;
        }
    }
    moves
}
