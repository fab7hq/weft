//! What a team's rows draw in their gutter: a dot per step and for the
//! coach, a square for Eval and Seal, and the lines `weft_core` gives
//! between rows, at the lane and row each one has. Nothing is laid out
//! here: a row's centre is its index times the row's height, a lane's x is
//! fixed by the look.

use crate::gpui::palette;
use crate::team::{Dot, Kind, Rows};

/// Where a look draws: its rows' height, the first lane's x, the step from
/// one lane to the next, and the gutter's least width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub row: f32,
    pub x0: f32,
    pub lane: f32,
    pub gutter: f32,
    /// A team still being made: every line is dashed.
    pub sketch: bool,
}

/// The team's page: one-line rows.
pub const PAGE: Look = Look { row: 40.0, x0: 18.0, lane: 16.0, gutter: 40.0, sketch: false };
/// The panel beside a making pane: two-line rows.
pub const PANEL: Look = Look { row: 52.0, x0: 16.0, lane: 14.0, gutter: 40.0, sketch: false };

/// One thing drawn in the gutter.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A filled dot, in its colour.
    Dot { x: f32, y: f32, fill: &'static str },
    /// A hollow ring, dashed while its agent is not written.
    Ring { x: f32, y: f32, missing: bool },
    /// A hollow square.
    Square { x: f32, y: f32 },
    /// A line through its points; dashed takes findings back.
    Path { points: Vec<(f32, f32)>, dashed: bool },
    /// A small arrowhead whose tip is at `(x, y)`, pointing left.
    Arrow { x: f32, y: f32 },
}

impl Look {
    pub fn x(&self, lane: usize) -> f32 {
        self.x0 + self.lane * lane as f32
    }

    pub fn y(&self, row: usize) -> f32 {
        self.row * row as f32 + self.row / 2.0
    }
}

/// The gutter's width: the look's, or wider to hold the last lane and the
/// findings going back past it.
pub fn width(rows: &Rows, look: Look) -> f32 {
    let last = look.x(rows.lanes.max(1) - 1);
    let lane = |i: usize| rows.lines.get(i).map_or(0, |l| l.lane);
    rows.edges.iter().filter(|e| e.back).fold(look.gutter.max(last + 10.0), |w, e| {
        w.max((last + 8.0).max(look.x(lane(e.to)) + 18.0) + 6.0)
    })
}

/// Everything the rows draw in their gutter: the lines first, the marks over them.
pub fn shapes(rows: &Rows, look: Look) -> Vec<Shape> {
    let lane = |i: usize| rows.lines.get(i).map_or(0, |l| l.lane);
    let mut out = Vec::new();
    for e in &rows.edges {
        let (xa, ya, xb, yb) =
            (look.x(lane(e.from)), look.y(e.from), look.x(lane(e.to)), look.y(e.to));
        if e.back {
            // Just past the last lane, and clear of the earlier dot.
            let right = (look.x(rows.lanes.max(1) - 1) + 8.0).max(xb + 18.0);
            let points = vec![(xa + 4.0, ya), (right, ya), (right, yb), (xb + 8.0, yb)];
            out.push(Shape::Path { points, dashed: true });
            out.push(Shape::Arrow { x: xb + 7.0, y: yb });
            continue;
        }
        let points = match lane(e.to).cmp(&lane(e.from)) {
            std::cmp::Ordering::Equal => vec![(xa, ya), (xb, yb)],
            // A fork: across first, then down.
            std::cmp::Ordering::Greater => vec![(xa, ya), (xb, ya + 16.0), (xb, yb)],
            // A join: down first, then across.
            std::cmp::Ordering::Less => vec![(xa, ya), (xa, yb - 16.0), (xb, yb)],
        };
        out.push(Shape::Path { points, dashed: false });
    }
    // The coach, after the Seal, is joined to it by no step: a dashed line,
    // as it learns from the Seals.
    for (i, l) in rows.lines.iter().enumerate().skip(1) {
        if l.kind == Kind::Coach && rows.lines[i - 1].kind == Kind::Seal {
            let x = look.x(l.lane);
            let points = vec![(x, look.y(i - 1) + 5.0), (x, look.y(i) - 5.0)];
            out.push(Shape::Path { points, dashed: true });
        }
    }
    for (i, l) in rows.lines.iter().enumerate() {
        let (x, y) = (look.x(l.lane), look.y(i));
        out.push(match l.dot {
            Dot::None => continue,
            Dot::Working => Shape::Dot { x, y, fill: palette::TEAL },
            Dot::Reported => Shape::Dot { x, y, fill: palette::MUTED },
            Dot::NeedsYou => Shape::Dot { x, y, fill: palette::AMBER_BORDER },
            Dot::Ring => Shape::Ring { x, y, missing: l.missing },
            Dot::Square => Shape::Square { x, y },
        });
    }
    out
}

/// The gutter as SVG, [`width`] wide and a row's height per row.
pub fn svg(rows: &Rows, look: Look) -> String {
    framed(rows, look, 0.0, look.row * rows.lines.len() as f32)
}

/// Row `i`'s part of the gutter, a row high: what a row draws beside it
/// when something sits between it and the next.
pub fn slice(rows: &Rows, look: Look, i: usize) -> String {
    framed(rows, look, look.row * i as f32, look.row)
}

/// Where the lines go on down past the bottom of row `i`: the x of each,
/// and whether it is dashed. Between two rows a line only runs straight down.
pub fn crossing(rows: &Rows, look: Look, i: usize) -> Vec<(f32, bool)> {
    let y = look.row * (i + 1) as f32;
    let mut out = Vec::new();
    for s in shapes(rows, look) {
        let Shape::Path { points, dashed } = s else { continue };
        for w in points.windows(2) {
            let ((xa, ya), (xb, yb)) = (w[0], w[1]);
            if xa == xb && ya.min(yb) < y && y < ya.max(yb) && !out.contains(&(xa, dashed)) {
                out.push((xa, dashed));
            }
        }
    }
    out
}

fn framed(rows: &Rows, look: Look, top: f32, h: f32) -> String {
    let w = width(rows, look);
    let faint = palette::DIM;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 {top} {w} {h}">"#
    );
    for s in shapes(rows, look) {
        out.push_str(&match s {
            Shape::Path { points, dashed } => {
                let d: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
                let dash = if dashed || look.sketch { r#" stroke-dasharray="3 3""# } else { "" };
                format!(
                    r#"<polyline points="{}" fill="none" stroke="{faint}" stroke-width="1.5"{dash}/>"#,
                    d.join(" ")
                )
            }
            Shape::Arrow { x, y } => format!(
                r#"<polyline points="{},{} {x},{y} {},{}" fill="none" stroke="{faint}" stroke-width="1.5"/>"#,
                x + 4.0,
                y - 3.5,
                x + 4.0,
                y + 3.5
            ),
            Shape::Dot { x, y, fill } => {
                format!(r#"<circle cx="{x}" cy="{y}" r="5" fill="{fill}"/>"#)
            }
            Shape::Ring { x, y, missing } => format!(
                r#"<circle cx="{x}" cy="{y}" r="4.5" fill="{}" stroke="{faint}" stroke-width="1.5"{}/>"#,
                palette::SURFACE,
                if missing { r#" stroke-dasharray="2 2""# } else { "" }
            ),
            Shape::Square { x, y } => format!(
                r#"<rect x="{}" y="{}" width="10" height="10" fill="{}" stroke="{faint}" stroke-width="1.5"/>"#,
                x - 5.0,
                y - 5.0,
                palette::SURFACE
            ),
        });
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{Edge, Line};

    fn line(kind: Kind, lane: usize, dot: Dot) -> Line {
        Line {
            kind,
            name: String::new(),
            app: String::new(),
            state: None,
            note: None,
            on: None,
            dot,
            pane: None,
            lane,
            changed: false,
            missing: false,
            faint: false,
        }
    }

    fn edge(from: usize, to: usize, back: bool) -> Edge {
        Edge { from, to, back }
    }

    fn paths(shapes: &[Shape]) -> Vec<(Vec<(f32, f32)>, bool)> {
        shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Path { points, dashed } => Some((points.clone(), *dashed)),
                _ => None,
            })
            .collect()
    }

    /// The lead, a scout forking to an analyst on lane 1, both joining a
    /// critic whose findings go back to the scout, then Eval and Seal.
    fn team() -> Rows {
        Rows {
            lines: vec![
                line(Kind::Lead, 0, Dot::None),
                line(Kind::Step, 0, Dot::Reported),
                line(Kind::Step, 1, Dot::Working),
                line(Kind::Step, 0, Dot::Ring),
                line(Kind::Eval, 0, Dot::Square),
                line(Kind::Seal, 0, Dot::Square),
            ],
            edges: vec![
                edge(1, 2, false),
                edge(1, 3, false),
                edge(2, 3, false),
                edge(3, 1, true),
                edge(3, 4, false),
                edge(4, 5, false),
            ],
            lanes: 2,
            panes: Vec::new(),
        }
    }

    #[test]
    fn a_fork_goes_across_then_down_a_join_down_then_across_a_lane_straight_down() {
        let shapes = shapes(&team(), PAGE);
        let lines = paths(&shapes);
        // Rows are 40 high: row 1's centre is 60; lane 0 at x 18, lane 1 at 34.
        assert_eq!(lines[0], (vec![(18.0, 60.0), (34.0, 76.0), (34.0, 100.0)], false), "fork");
        assert_eq!(lines[1], (vec![(18.0, 60.0), (18.0, 140.0)], false), "same lane");
        assert_eq!(lines[2], (vec![(34.0, 100.0), (34.0, 124.0), (18.0, 140.0)], false), "join");
        assert_eq!(lines[4], (vec![(18.0, 140.0), (18.0, 180.0)], false), "to Eval");
        assert_eq!(lines[5], (vec![(18.0, 180.0), (18.0, 220.0)], false), "Eval to Seal");
    }

    #[test]
    fn findings_go_back_dashed_right_of_every_lane_to_an_arrow_at_the_earlier_dot() {
        let shapes = shapes(&team(), PAGE);
        // Past the last lane: 18 + 16 * 1 + 8, as the cards draw it.
        assert_eq!(
            paths(&shapes)[3],
            (vec![(22.0, 140.0), (42.0, 140.0), (42.0, 60.0), (26.0, 60.0)], true)
        );
        assert!(shapes.contains(&Shape::Arrow { x: 25.0, y: 60.0 }));
    }

    #[test]
    fn what_sits_under_a_row_has_the_lines_that_go_on_past_it_and_no_more() {
        // Under the scout (row 1, its bottom at 80): its own lane, the fork
        // to the analyst, and the findings coming back, dashed.
        assert_eq!(crossing(&team(), PAGE, 1), [(34.0, false), (18.0, false), (42.0, true)]);
        assert_eq!(crossing(&team(), PAGE, 3), [(18.0, false)], "the critic on to Eval");
        assert!(crossing(&team(), PAGE, 5).is_empty(), "nothing past the Seal");
        let slice = slice(&team(), PAGE, 1);
        assert!(slice.contains(r#"height="40" viewBox="0 40 48 40""#), "{slice}");
    }

    #[test]
    fn the_lead_has_no_mark_a_step_its_dot_and_eval_and_seal_a_square() {
        let marks: Vec<Shape> = shapes(&team(), PANEL)
            .into_iter()
            .filter(|s| !matches!(s, Shape::Path { .. } | Shape::Arrow { .. }))
            .collect();
        // Panel rows are 52 high, lanes 14 apart from x 16.
        assert_eq!(
            marks,
            [
                Shape::Dot { x: 16.0, y: 78.0, fill: palette::MUTED },
                Shape::Dot { x: 30.0, y: 130.0, fill: palette::TEAL },
                Shape::Ring { x: 16.0, y: 182.0, missing: false },
                Shape::Square { x: 16.0, y: 234.0 },
                Shape::Square { x: 16.0, y: 286.0 },
            ]
        );
        let svg = svg(&team(), PANEL);
        assert!(
            svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="44" height="312""#)
        );
    }
}
