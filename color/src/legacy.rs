//! CSS sRGB shared by colour folding and the no_std open style reader.
#[path = "named.rs"]
mod named;

use exact_num::css_f64 as number;

/// A legacy colour: sRGB channels 0–255 and alpha 0–1, non-premultiplied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba8 {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 0–1.
    pub a: f64,
}

/// A colour written without a function.
pub(super) fn simple(s: &str) -> Option<Rgba8> {
    if let Some(hex) = s.strip_prefix('#') {
        return hex_color(hex);
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba8 {
            r: 0,
            g: 0,
            b: 0,
            a: 0.0,
        });
    }
    named::named(s).map(|[r, g, b]| Rgba8 { r, g, b, a: 1.0 })
}

fn hex_color(hex: &str) -> Option<Rgba8> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).ok();
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let (r, g, b, a) = match hex.len() {
        3 | 4 => {
            let d = |i| digit(i).map(|v| v * 17);
            let a = if hex.len() == 4 { d(3)? } else { 255 };
            (d(0)?, d(1)?, d(2)?, a)
        }
        6 | 8 => {
            let a = if hex.len() == 8 { pair(6)? } else { 255 };
            (pair(0)?, pair(2)?, pair(4)?, a)
        }
        _ => return None,
    };
    Some(Rgba8 {
        r,
        g,
        b,
        a: a as f64 / 255.0,
    })
}

/// A component; an angle is in degrees. Only a hue takes an angle (Chrome
/// drops `rgb(90deg 0 0)`).
#[derive(Debug, Clone, Copy)]
pub(super) enum Arg {
    Num(f64),
    Pct(f64),
    Angle(f64),
}

pub(super) fn component(t: &str) -> Option<Arg> {
    if t == "none" {
        return Some(Arg::Num(0.0));
    }
    if let Some(p) = t.strip_suffix('%') {
        return number(p).map(Arg::Pct);
    }
    for (unit, per_degree) in [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 180.0 / core::f64::consts::PI),
        ("turn", 360.0),
    ] {
        if let Some(v) = t.strip_suffix(unit) {
            return number(v).map(|v| Arg::Angle(v * per_degree));
        }
    }
    number(t).map(Arg::Num)
}

/// CSS's white space: a space, a tab or a newline, of which `\r` and `\f`
/// are two (CSS Syntax 3 §3.3, §4.2), not every Unicode space.
pub(super) const SPACE: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];

pub(super) fn trim(s: &str) -> &str {
    s.trim_matches(SPACE)
}

/// The words of `s` between CSS's white space.
pub(super) fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(SPACE).filter(|w| !w.is_empty())
}

/// `a, b, c[, d]` or `a b c [/ d]`.
pub(super) fn args(body: &str) -> Option<([&str; 3], Option<&str>)> {
    let body = trim(body);
    if body.contains(',') {
        let mut parts = body.split(',').map(trim);
        let channels = [parts.next()?, parts.next()?, parts.next()?];
        let alpha = parts.next();
        // Comma-separated syntax takes no `none` or slash (CSS Color 4 §4.1.2).
        if parts.next().is_some()
            || channels
                .into_iter()
                .chain(alpha)
                .any(|p| p.is_empty() || p.contains(' ') || p.contains('/') || p == "none")
        {
            return None;
        }
        return Some((channels, alpha));
    }
    let (main, alpha) = match body.split_once('/') {
        Some((m, a)) => (m, Some(trim(a))),
        None => (body, None),
    };
    let mut parts = words(main);
    let channels = [parts.next()?, parts.next()?, parts.next()?];
    (parts.next().is_none() && alpha != Some("")).then_some((channels, alpha))
}

pub(super) fn alpha_value(t: Option<&str>) -> Option<f64> {
    let a = match t.map(component) {
        None => 1.0,
        Some(Some(Arg::Num(v))) => v,
        Some(Some(Arg::Pct(p))) => p / 100.0,
        Some(Some(Arg::Angle(_)) | None) => return None,
    };
    Some(a.clamp(0.0, 1.0))
}

pub(super) fn channel(v: f64) -> u8 {
    super::round(v.clamp(0.0, 255.0)) as u8
}

/// The 8-bit colour and the colour as written.
pub(super) fn function(name: &str, body: &str) -> Option<(Rgba8, [f64; 3], [bool; 4])> {
    let (parts, alpha) = args(body)?;
    let [x, y, z] = parts.map(component);
    let c = [x?, y?, z?];
    let a = alpha_value(alpha)?;
    let legacy = body.contains(',');
    let mut missing = [false; 4];
    for (i, part) in parts.iter().enumerate() {
        missing[i] = *part == "none";
    }
    missing[3] = alpha == Some("none");
    match name {
        "rgb" | "rgba" => {
            // Legacy syntax: all numbers or all percentages.
            let pct = c.iter().filter(|x| matches!(x, Arg::Pct(_))).count();
            if legacy && pct != 0 && pct != 3 {
                return None;
            }
            let v = |x: Arg| match x {
                Arg::Num(n) => Some(n.clamp(0.0, 255.0)),
                Arg::Pct(p) => Some((p * 255.0 / 100.0).clamp(0.0, 255.0)),
                Arg::Angle(_) => None,
            };
            let v = [v(c[0])?, v(c[1])?, v(c[2])?];
            Some((
                Rgba8 {
                    r: channel(v[0]),
                    g: channel(v[1]),
                    b: channel(v[2]),
                    a,
                },
                v.map(|x| x / 255.0),
                missing,
            ))
        }
        "hsl" | "hsla" | "hwb" => {
            let (Arg::Num(h) | Arg::Angle(h)) = c[0] else {
                return None;
            };
            // hsl() clamps its saturation and lightness to 100%; hwb()'s
            // whiteness and blackness have no upper bound, `hwb()` scaling a
            // sum over 100% down (CSS Color 4 §7, §8).
            let top = if name == "hwb" { f64::INFINITY } else { 1.0 };
            let frac = |x: Arg| match x {
                Arg::Pct(p) => Some((p / 100.0).clamp(0.0, top)),
                Arg::Num(n) if !legacy => Some((n / 100.0).clamp(0.0, top)),
                Arg::Num(_) | Arg::Angle(_) => None,
            };
            let (s, l) = (frac(c[1])?, frac(c[2])?);
            let (r, g, b) = if name == "hwb" {
                if legacy {
                    return None;
                }
                hwb(h, s, l)
            } else {
                hsl(h, s, l)
            };
            Some((
                Rgba8 {
                    r: channel(r * 255.0),
                    g: channel(g * 255.0),
                    b: channel(b * 255.0),
                    a,
                },
                [degrees(h), s * 100.0, l * 100.0],
                missing,
            ))
        }
        _ => None,
    }
}

fn degrees(h: f64) -> f64 {
    let h = h % 360.0;
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

pub(crate) fn hsl(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let h = degrees(h);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

pub(crate) fn hwb(h: f64, w: f64, b: f64) -> (f64, f64, f64) {
    if w + b >= 1.0 {
        let g = w / (w + b);
        return (g, g, g);
    }
    let (r, g, bl) = hsl(h, 1.0, 0.5);
    let f = |c: f64| c * (1.0 - w - b) + w;
    (f(r), f(g), f(bl))
}
