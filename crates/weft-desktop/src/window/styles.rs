//! The styles an element names, as GPUI draws them.

use super::*;

/// One style on a div; the div untouched, as an error, for one the window
/// does not draw.
#[allow(clippy::result_large_err)]
pub(super) fn style(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    match k {
        // The text's own, taken before the box is built.
        "color" | "font-size" | "font-weight" | "font-family" | "line-height" | "white-space"
        | "text-overflow" | "align-self" | "z-index" => Ok(d),
        // Drawn once the box is built: it pulses.
        "animation" => Ok(d),
        _ => laying_out(d, k, v)
            .or_else(|d| sizing(d, k, v))
            .or_else(|d| padding(d, k, v))
            .or_else(|d| painting(d, k, v))
            .or_else(|d| bordering(d, k, v))
            .or_else(|d| placing(d, k, v)),
    }
}

/// A style that says how a box lays out what it holds; the div untouched, as
/// an error, for any other.
#[allow(clippy::result_large_err)]
fn laying_out(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    Ok(match k {
        "text-align" => match v {
            "center" => d.text_center(),
            "right" => d.text_right(),
            _ => d,
        },
        "display" => match v {
            "flex" => d.flex(),
            "none" => d.hidden(),
            _ => d,
        },
        "flex-direction" => match v {
            "row" => d.flex().flex_row(),
            "column" => d.flex().flex_col(),
            _ => d,
        },
        "align-items" => match v {
            "center" => d.items_center(),
            "flex-start" => d.items_start(),
            "flex-end" => d.items_end(),
            "baseline" => d.items_baseline(),
            _ => d,
        },
        "justify-content" => match v {
            "space-between" => d.justify_between(),
            "center" => d.justify_center(),
            "flex-end" => d.justify_end(),
            _ => d,
        },
        "flex-wrap" if v == "wrap" => d.flex_wrap(),
        "flex-wrap" => d,
        "gap" => match parse_px(v) {
            Some(n) => d.gap(px(n)),
            None => d,
        },
        "overflow" if v == "hidden" => d.overflow_hidden(),
        "overflow-x" if v == "hidden" => d.overflow_x_hidden(),
        "overflow" | "overflow-x" | "overflow-y" => d,
        _ => return Err(d),
    })
}

/// A style that says how large a box is; the div untouched, as an error, for
/// any other.
#[allow(clippy::result_large_err)]
fn sizing(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    let n = parse_px(v);
    Ok(match k {
        "flex" if v.starts_with('1') => d.flex_1().min_w_0().min_h_0(),
        "flex" => d,
        "flex-shrink" if v == "0" => d.flex_shrink_0(),
        "flex-shrink" => d,
        "width" if v == "100%" => d.w_full(),
        "width" => match n {
            Some(n) => d.w(px(n)),
            None => d,
        },
        "height" if v == "100%" => d.h_full(),
        "height" => match n {
            Some(n) => d.h(px(n)),
            None => d,
        },
        "min-width" => match n {
            Some(n) => d.min_w(px(n)),
            None => d,
        },
        "min-height" => match n {
            Some(n) => d.min_h(px(n)),
            None => d,
        },
        "max-width" if v == "100%" => d.max_w_full(),
        "max-width" => match n {
            Some(n) => d.max_w(px(n)),
            None => d,
        },
        "max-height" => match n {
            Some(n) => d.max_h(px(n)),
            None => d,
        },
        _ => return Err(d),
    })
}

/// The room a box keeps inside its edges; the div untouched, as an error, for
/// any other style.
#[allow(clippy::result_large_err)]
fn padding(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    let side = || px(parse_px(v).unwrap_or(0.0));
    Ok(match k {
        "padding" => {
            let (t, r, b, l) = parse_box_edges(v);
            d.pt(px(t)).pr(px(r)).pb(px(b)).pl(px(l))
        }
        "padding-top" => d.pt(side()),
        "padding-right" => d.pr(side()),
        "padding-bottom" => d.pb(side()),
        "padding-left" => d.pl(side()),
        _ => return Err(d),
    })
}

/// What a box is filled with and how clearly it shows; the div untouched, as
/// an error, for any other style.
#[allow(clippy::result_large_err)]
fn painting(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    Ok(match k {
        "opacity" => match v.parse::<f32>() {
            Ok(o) => d.opacity(o.clamp(0.0, 1.0)),
            Err(_) => d,
        },
        "background" if v == "transparent" => d,
        "background" => d.bg(parse_color(v)),
        _ => return Err(d),
    })
}

/// A box's lines and corners; the div untouched, as an error, for any other
/// style.
#[allow(clippy::result_large_err)]
fn bordering(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    Ok(match k {
        "border-color" => match parse_border_color(v) {
            Some(c) => d.border_color(c),
            None => d,
        },
        "border-radius" => match parse_px(v) {
            Some(n) => d.rounded(px(n)),
            None => d,
        },
        "border" => match parse_border_color(v) {
            Some(c) => {
                let d = if v.starts_with("2px") { d.border_2() } else { d.border_1() };
                let d = d.border_color(c);
                if v.contains("dashed") { d.border_dashed() } else { d }
            }
            None => d,
        },
        "border-top" => match parse_border_color(v) {
            Some(c) => {
                if v.starts_with("2px") { d.border_t_2() } else { d.border_t_1() }.border_color(c)
            }
            None => d,
        },
        "border-bottom" => match parse_border_color(v) {
            Some(c) => d.border_b_1().border_color(c),
            None => d,
        },
        "border-right" => match parse_border_color(v) {
            Some(c) => d.border_r_1().border_color(c),
            None => d,
        },
        "border-left" => match parse_border_color(v) {
            Some(c) => {
                if v.starts_with("2px") { d.border_l_2() } else { d.border_l_1() }.border_color(c)
            }
            None => d,
        },
        _ => return Err(d),
    })
}

/// Where a box lies in its parent; the div untouched, as an error, for any
/// other style and for a side that is no length.
#[allow(clippy::result_large_err)]
fn placing(d: Div, k: &str, v: &str) -> std::result::Result<Div, Div> {
    let n = parse_px(v);
    Ok(match k {
        "position" => match v {
            "absolute" => d.absolute(),
            "relative" => d.relative(),
            _ => d,
        },
        "inset" if v == "0" => d.inset_0(),
        "inset" => d,
        "top" => match (n, percent(v)) {
            (Some(n), _) => d.top(px(n)),
            (None, Some(f)) => d.top(relative(f)),
            _ => return Err(d),
        },
        "left" => match (n, percent(v)) {
            (Some(n), _) => d.left(px(n)),
            (None, Some(f)) => d.left(relative(f)),
            _ => return Err(d),
        },
        "right" => match (n, percent(v)) {
            (Some(n), _) => d.right(px(n)),
            (None, Some(f)) => d.right(relative(f)),
            _ => return Err(d),
        },
        "bottom" => match (n, percent(v)) {
            (Some(n), _) => d.bottom(px(n)),
            (None, Some(f)) => d.bottom(relative(f)),
            _ => return Err(d),
        },
        _ => return Err(d),
    })
}

/// `50%` as a fraction.
fn percent(s: &str) -> Option<f32> {
    s.trim().strip_suffix('%')?.parse::<f32>().ok().map(|p| p / 100.0)
}

pub(super) fn parse_px(s: &str) -> Option<f32> {
    s.trim().trim_end_matches("px").parse::<f32>().ok()
}

fn parse_box_edges(s: &str) -> (f32, f32, f32, f32) {
    let parts: Vec<f32> = s.split_whitespace().map(|p| parse_px(p).unwrap_or(0.0)).collect();
    match parts.as_slice() {
        [all] => (*all, *all, *all, *all),
        [v, h] => (*v, *h, *v, *h),
        [t, h, b] => (*t, *h, *b, *h),
        [t, r, b, l, ..] => (*t, *r, *b, *l),
        [] => (0.0, 0.0, 0.0, 0.0),
    }
}

fn parse_border_color(s: &str) -> Option<Rgba> {
    let color_str = s.split_whitespace().last()?;
    if color_str == "none" || color_str == "transparent" {
        return None;
    }
    Some(parse_color(color_str))
}

pub(super) fn parse_color(s: &str) -> Rgba {
    let s = palette::shown(s);
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6
            && let Ok(val) = u32::from_str_radix(hex, 16)
        {
            return rgba((val << 8) | 0xff);
        }
        if hex.len() == 8
            && let Ok(val) = u32::from_str_radix(hex, 16)
        {
            return rgba(val);
        }
    }
    rgba(0x00000000)
}
