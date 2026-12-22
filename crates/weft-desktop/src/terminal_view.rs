//! A pane's terminal, painted from its cells: backgrounds as rectangles,
//! text as runs of one style placed on the cell grid, and the cursor. Each
//! pane takes the size its own rectangle holds.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui::{
    App, Bounds, Context, Font, FontFeatures, FontStyle, FontWeight, Hsla, IntoElement, Pixels,
    Render, Rgba, SharedString, StrikethroughStyle, Styled, TextAlign, TextRun, UnderlineStyle,
    Window, canvas, fill, font, point, px, size,
};
use weft_term::palette::{self, Rgb};

use crate::window::SharedState;

pub const FONT: &str = crate::fonts::MONO;
pub const FONT_SIZE: f32 = 12.0;
pub const LINE_HEIGHT: f32 = 18.0;

/// The rows and columns a rectangle holds, at least one of each.
pub fn grid_size(width: f32, height: f32, cell_width: f32, line_height: f32) -> (u16, u16) {
    let rows = (height / line_height).floor().max(1.0);
    let cols = (width / cell_width).floor().max(1.0);
    (rows.min(u16::MAX as f32) as u16, cols.min(u16::MAX as f32) as u16)
}

/// A pane's terminal as a view of its own: its output redraws it, and the
/// window around it keeps the layout it had.
pub(crate) struct TerminalView {
    shared: Arc<Mutex<SharedState>>,
    project: PathBuf,
    pane: u32,
    /// How many times it was drawn, for a test.
    pub(crate) drawn: usize,
}

impl TerminalView {
    pub(crate) fn new(shared: Arc<Mutex<SharedState>>, project: PathBuf, pane: u32) -> Self {
        TerminalView { shared, project, pane, drawn: 0 }
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        terminal(Arc::clone(&self.shared), self.project.clone(), self.pane)
    }
}

/// The terminal of `pane` in `project`, filling its parent. It sizes the
/// pane from its rectangle, then paints the rows the pane keeps up to date,
/// reading them where they are.
pub(crate) fn terminal(
    shared: Arc<Mutex<SharedState>>,
    project: PathBuf,
    pane: u32,
) -> impl IntoElement {
    let painting = Arc::clone(&shared);
    let at = project.clone();
    canvas(
        move |bounds, window, _cx| {
            let cell_width = cell_width(window);
            let (rows, cols) = grid_size(
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
                cell_width,
                LINE_HEIGHT,
            );
            if let Ok(mut guard) = shared.lock() {
                guard.grids.insert((project.clone(), pane), (bounds.origin, cell_width));
                guard.app.resize_pane(&project, pane, rows, cols);
            }
            cell_width
        },
        move |bounds, cell_width, window, cx| {
            let Ok(guard) = painting.lock() else { return };
            if let Some(view) = guard.app.pane_view(&at, pane) {
                let cursor = view.cursor_visible().then(|| view.cursor());
                paint(bounds, view.screen(), cursor, cell_width, window, cx);
            }
        },
    )
    .size_full()
}

/// The grid's font: one character to a cell, so no ligatures, as
/// xterm.js draws it on the web.
fn grid_font() -> Font {
    Font { features: FontFeatures::disable_ligatures(), ..font(FONT) }
}

fn cell_width(window: &Window) -> f32 {
    let text = window.text_system();
    let id = text.resolve_font(&grid_font());
    text.advance(id, px(FONT_SIZE), 'm').map(|s| f32::from(s.width)).unwrap_or(FONT_SIZE * 0.6)
}

fn paint(
    bounds: Bounds<Pixels>,
    cells: &[Vec<weft_term::Cell>],
    cursor: Option<(u16, u16)>,
    cw: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let at = |row: usize, col: usize| {
        point(bounds.origin.x + px(col as f32 * cw), bounds.origin.y + px(row as f32 * LINE_HEIGHT))
    };
    let light = crate::gpui::palette::light();
    for (r, row) in cells.iter().enumerate() {
        let cursor_col = cursor.filter(|c| c.0 as usize == r).map(|c| c.1 as usize);
        // Backgrounds: one rectangle per run of the same colour.
        let mut c = 0;
        while c < row.len() {
            let colour = background(&row[c], light);
            let start = c;
            while c < row.len() && background(&row[c], light) == colour {
                c += 1;
            }
            if let Some(colour) = colour {
                let area = size(px((c - start) as f32 * cw), px(LINE_HEIGHT));
                window.paint_quad(fill(Bounds { origin: at(r, start), size: area }, hsla(colour)));
            }
        }
        if let Some(col) = cursor_col {
            let width = if row.get(col).is_some_and(|cell| cell.wide) { 2.0 } else { 1.0 };
            let area = size(px(width * cw), px(LINE_HEIGHT));
            window.paint_quad(fill(
                Bounds { origin: at(r, col), size: area },
                hsla(on_sheet(palette::CURSOR, light)),
            ));
        }
        // Text: runs of one style, each placed at its own column so a glyph
        // of another width never moves the ones after it.
        let mut c = 0;
        while c < row.len() {
            let start = c;
            let style = Style::of(&row[c], cursor_col == Some(c), light);
            let mut text = String::new();
            loop {
                let cell = &row[c];
                text.push_str(&cell.text);
                c += 1;
                let alone = !cell.text.is_ascii() || cursor_col == Some(start);
                if alone
                    || c >= row.len()
                    || !row[c].text.is_ascii()
                    || row[c].text.is_empty()
                    || cursor_col == Some(c)
                    || Style::of(&row[c], false, light) != style
                {
                    break;
                }
            }
            if text.trim().is_empty() && !style.underline && !style.strike {
                continue;
            }
            let run = style.run(text.len());
            let shaped = window.text_system().shape_line(
                SharedString::from(text),
                px(FONT_SIZE),
                &[run],
                None,
            );
            let _ = shaped.paint(at(r, start), px(LINE_HEIGHT), TextAlign::Left, None, window, cx);
        }
    }
}

fn background(cell: &weft_term::Cell, light: bool) -> Option<Rgb> {
    let bg = if cell.selected { Some(palette::SELECTION) } else { cell.bg };
    bg.map(|c| on_sheet(c, light))
}

/// A colour of the terminal's own as the sheet draws it: on the light sheet,
/// its light foreground, background and selection.
fn on_sheet(c: Rgb, light: bool) -> Rgb {
    match c {
        _ if !light => c,
        palette::FOREGROUND => palette::LIGHT_FOREGROUND,
        palette::BACKGROUND => palette::LIGHT_BACKGROUND,
        palette::SELECTION => palette::LIGHT_SELECTION,
        _ => c,
    }
}

/// Text that reads on `bg`: a program that coloured it for a dark ground
/// keeps its colour, taken darker (or, on a dark cell, lighter) until it
/// stands out as body text must, at 4.5:1.
fn readable(fg: Rgb, bg: Rgb) -> Rgb {
    let toward = if luminance(bg) > 0.18 { 0.0 } else { 255.0 };
    let mut c = fg;
    for step in 1..=10 {
        if contrast(c, bg) >= 4.5 {
            break;
        }
        let k = step as f32 / 10.0;
        let mix = |v: u8| (v as f32 + (toward - v as f32) * k).round() as u8;
        c = Rgb { r: mix(fg.r), g: mix(fg.g), b: mix(fg.b) };
    }
    c
}

/// How light a colour looks, 0 to 1, as WCAG measures it.
fn luminance(c: Rgb) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    fg: Rgb,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Style {
    /// A cell's style; under the cursor its text takes the background. On
    /// the light sheet its text is made to read on its ground.
    fn of(cell: &weft_term::Cell, under_cursor: bool, light: bool) -> Style {
        let fg = match background(cell, light) {
            _ if under_cursor => on_sheet(palette::BACKGROUND, light),
            _ if !light => cell.fg,
            ground => {
                readable(on_sheet(cell.fg, true), ground.unwrap_or(palette::LIGHT_BACKGROUND))
            }
        };
        Style {
            fg,
            bold: cell.bold,
            italic: cell.italic,
            underline: cell.underline,
            strike: cell.strike,
        }
    }

    fn run(&self, len: usize) -> TextRun {
        let mut f = grid_font();
        if self.bold {
            f.weight = FontWeight::BOLD;
        }
        if self.italic {
            f.style = FontStyle::Italic;
        }
        let color = hsla(self.fg);
        TextRun {
            len,
            font: f,
            color,
            background_color: None,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(color),
                wavy: false,
            }),
            strikethrough: self
                .strike
                .then_some(StrikethroughStyle { thickness: px(1.0), color: Some(color) }),
        }
    }
}

fn hsla(c: Rgb) -> Hsla {
    Rgba { r: c.r as f32 / 255.0, g: c.g as f32 / 255.0, b: c.b as f32 / 255.0, a: 1.0 }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the light sheet, the terminal's own text is dark, and text a
    /// program coloured for a dark ground is darkened until it reads; on
    /// the dark sheet nothing changes.
    #[test]
    fn text_reads_on_the_light_sheet() {
        let cell = |fg| weft_term::Cell {
            text: "a".into(),
            fg,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            wide: false,
            selected: false,
        };
        let own = Style::of(&cell(palette::FOREGROUND), false, true);
        assert_eq!(own.fg, palette::LIGHT_FOREGROUND);
        let white = Rgb { r: 255, g: 255, b: 255 };
        let faint = Style::of(&cell(white), false, true).fg;
        assert!(contrast(faint, palette::LIGHT_BACKGROUND) >= 4.5, "{faint:?}");
        assert_eq!(Style::of(&cell(white), false, false).fg, white);
    }

    #[test]
    fn the_grid_draws_each_character_in_its_own_cell_without_ligatures() {
        let f = grid_font();
        assert_eq!(f.family.as_ref(), crate::fonts::MONO);
        assert!(f.features.tag_value_list().contains(&("calt".to_string(), 0)));
    }

    #[test]
    fn a_rectangle_holds_whole_cells_only() {
        assert_eq!(grid_size(723.0, 541.0, 7.2, 18.0), (30, 100));
        assert_eq!(grid_size(0.0, 0.0, 7.2, 18.0), (1, 1), "never nothing");
    }

    /// The window's pane area cut as each split layout cuts it: every pane
    /// gets the size its own rectangle holds, and four panes four sizes.
    #[test]
    fn each_split_pane_gets_its_own_size() {
        let (w, h, cw, lh) = (1200.0, 720.0, 7.2, 18.0);
        let single = [grid_size(w, h, cw, lh)];
        let two_columns = [grid_size(w / 2.0, h, cw, lh), grid_size(w / 2.0, h, cw, lh)];
        let two_rows = [grid_size(w, h / 2.0, cw, lh), grid_size(w, h / 2.0, cw, lh)];
        let three_right = [
            grid_size(w / 2.0, h, cw, lh),
            grid_size(w / 2.0, h / 2.0, cw, lh),
            grid_size(w / 2.0, h / 2.0, cw, lh),
        ];
        assert_eq!(single, [(40, 166)]);
        assert_eq!(two_columns, [(40, 83), (40, 83)]);
        assert_eq!(two_rows, [(20, 166), (20, 166)]);
        assert_eq!(three_right, [(40, 83), (20, 83), (20, 83)]);
        // A grid whose panes the person dragged to four different sizes.
        let four: Vec<_> = [(700.0, 400.0), (500.0, 400.0), (700.0, 320.0), (500.0, 320.0)]
            .iter()
            .map(|&(pw, ph)| grid_size(pw, ph, cw, lh))
            .collect();
        assert_eq!(four, [(22, 97), (22, 69), (17, 97), (17, 69)]);
    }
}
