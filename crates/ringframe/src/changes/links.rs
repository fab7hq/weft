//! Which change belongs to which requirement, by the names both use.

use super::*;

/// A link between a requirement and a unit, with its score and what made it.
#[derive(Clone, Debug)]
pub struct Link {
    pub requirement: String,
    pub unit: String,
    pub score: f64,
    pub via: Vec<&'static str>,
}

impl Link {
    pub fn to_json(&self) -> Value {
        json!({"requirement": self.requirement, "unit": self.unit,
               "score": (self.score * 10.0).round() / 10.0, "via": self.via})
    }
}

/// What links requirements to units: each unit's home, each requirement's
/// evidence.
#[derive(Clone, Debug, Default)]
pub struct Links {
    pub homes: Vec<Link>,
    pub evidence: BTreeMap<String, Vec<Link>>,
}

/// The least score that links: what one name found in a single unit gives,
/// `ln((N+1)/2) + 1` for N units (about 6 on a change of 260 windows).
pub fn link_threshold(units: usize) -> f64 {
    ((units as f64 + 1.0) / 2.0).ln() + 1.0
}

/// How many units a requirement keeps as its evidence.
pub const EVIDENCE: usize = 4;

pub(super) const K1: f64 = 1.2;

pub(super) const B: f64 = 0.75;

/// A name in more of the units than this share links nothing.
pub(super) const HUB: f64 = 0.35;

pub(crate) fn names_path(paths: &BTreeSet<String>, path: &str) -> bool {
    let path = path.to_lowercase();
    let path = path.strip_prefix("../").unwrap_or(&path);
    paths.iter().any(|p| {
        path == p
            || path.ends_with(&format!("/{p}"))
            || (p.contains('/')
                && (path.starts_with(&format!("{p}/"))
                    || format!("/{path}").contains(&format!("/{p}/"))))
    })
}

/// Score every local requirement against every unit (spec §4).
pub fn links(reqs: &[Requirement], names: &Names, units: &[Unit]) -> Links {
    let mut names = names.clone();
    let unit_names = units_names(&mut names, units);
    scored(reqs, &names, units, &unit_names)
}

/// What each unit links by: the names in its changed lines and its path.
pub(super) fn units_names(names: &mut Names, units: &[Unit]) -> Vec<BTreeSet<String>> {
    units
        .iter()
        .map(|u| {
            let text: String = u.lines.iter().map(|(_, l)| format!("{l}\n")).collect();
            let mut n = names.of(&text);
            n.extend(names.of(&u.path.replace('/', " ")));
            n
        })
        .collect()
}

/// `links`, with each unit's names already read.
pub(super) fn scored(
    reqs: &[Requirement],
    names: &Names,
    units: &[Unit],
    unit_names: &[BTreeSet<String>],
) -> Links {
    let n = units.len().max(1) as f64;
    let mut df: BTreeMap<&str, usize> = BTreeMap::new();
    for ns in unit_names {
        for t in ns {
            *df.entry(t.as_str()).or_default() += 1;
        }
    }
    let idf = |t: &str| -> f64 {
        let d = df.get(t).copied().unwrap_or(0) as f64;
        if d > HUB * n { 0.0 } else { ((n + 1.0) / (d + 1.0)).ln() + 1.0 }
    };
    let weight = |t: &str| idf(t) * if names.is_code(t) { 1.0 } else { 0.25 };
    let local: Vec<&Requirement> = reqs.iter().filter(|r| r.kind == "local").collect();
    let avg = local.iter().map(|r| r.names.len()).sum::<usize>() as f64 / local.len().max(1) as f64;
    let mut all: Vec<Link> = Vec::new();
    for (i, u) in units.iter().enumerate() {
        if u.class == "mechanical" {
            continue;
        }
        let parts: BTreeSet<String> =
            u.path.to_lowercase().split('/').map(str::to_string).collect();
        for r in &local {
            let shared: Vec<&String> = unit_names[i].intersection(&r.names).collect();
            let named = names_path(&r.paths, &u.path);
            let alias = r.aliases.iter().any(|a| parts.contains(a));
            if !(named || alias || shared.iter().any(|t| names.is_code(t) && idf(t) > 0.0)) {
                continue;
            }
            let norm = K1 * (1.0 - B + B * r.names.len() as f64 / avg.max(1.0));
            let mut score: f64 = shared.iter().map(|t| weight(t) * (K1 + 1.0) / (1.0 + norm)).sum();
            let mut via = vec![];
            if !shared.is_empty() {
                via.push("names");
            }
            if named {
                score += 15.0;
                via.push("path");
            }
            if alias {
                score += 8.0;
                via.push("alias");
            }
            let hinted: f64 = unit_names[i].intersection(&r.hint).map(|t| weight(t)).sum();
            if hinted > 0.0 {
                score += 0.3 * hinted;
                via.push("as_built");
            }
            all.push(Link { requirement: r.id.clone(), unit: u.key.clone(), score, via });
        }
    }
    let mut out = Links::default();
    let mut best: BTreeMap<&str, &Link> = BTreeMap::new();
    for l in &all {
        let e = best.entry(l.unit.as_str()).or_insert(l);
        if l.score > e.score || (l.score == e.score && l.requirement < e.requirement) {
            *e = l;
        }
    }
    let link = link_threshold(units.len());
    out.homes = best.values().filter(|l| l.score >= link).map(|l| (*l).clone()).collect();
    for r in &local {
        let mut mine: Vec<&Link> =
            all.iter().filter(|l| l.requirement == r.id && l.score >= link).collect();
        mine.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.unit.cmp(&b.unit)));
        out.evidence.insert(r.id.clone(), mine.into_iter().take(EVIDENCE).cloned().collect());
    }
    out
}
