//! Lower the current engine's canonical grid syntax to the core solver's track recipes.
use exact_core::layout_seam::{LayoutDriver, GRID_TRACK_LIMIT};
use exact_core_layout::templates::{install, Breadth, Track};
use exact_plan::Plan;

pub fn tracks(text: &str) -> Option<Vec<Track>> {
    let tracks = exact_kernel_style::style::GridTracks::parse(text)?;
    if tracks.css() == "none" {
        return Some(Vec::new());
    }
    let mut result = Vec::new();
    let mut has_auto = false;
    lower(tracks.css(), &mut result, &mut has_auto)?;
    Some(result)
}

fn lower(text: &str, result: &mut Vec<Track>, has_auto: &mut bool) -> Option<()> {
    let mut start = 0;
    let mut depth = 0;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ' ' if depth == 0 => {
                let word = &text[start..i];
                start = i + 1;
                if !word.is_empty() {
                    let free = GRID_TRACK_LIMIT.checked_sub(result.len())?;
                    if free == 0 {
                        return None;
                    }
                    if let Some(args) = function(word, "repeat(") {
                        let (count, inner) = split_top_comma(args)?;
                        let count = count.trim();
                        if matches!(count, "auto-fill" | "auto-fit") {
                            if *has_auto {
                                return None;
                            }
                            *has_auto = true;
                            let mut group = Vec::new();
                            let mut nested = true;
                            lower(inner.trim(), &mut group, &mut nested)?;
                            if group.is_empty() || group.len() > free {
                                return None;
                            }
                            let fit = count == "auto-fit";
                            for t in group {
                                let wrapped = match (fit, t) {
                                    (false, Track::Size(b)) => Track::AutoFill(b, None),
                                    (false, Track::MinMax(lo, hi)) => Track::AutoFill(lo, Some(hi)),
                                    (true, Track::Size(b)) => Track::AutoFit(b, None),
                                    (true, Track::MinMax(lo, hi)) => Track::AutoFit(lo, Some(hi)),
                                    _ => return None,
                                };
                                result.push(wrapped);
                            }
                        } else {
                            let count = count.parse::<usize>().ok()?;
                            let mut group = Vec::new();
                            let mut nested = true;
                            lower(inner.trim(), &mut group, &mut nested)?;
                            if count.checked_mul(group.len())? > free {
                                return None;
                            }
                            for _ in 0..count {
                                result.extend_from_slice(&group);
                            }
                        }
                    } else {
                        result.push(track(word)?);
                    }
                }
            }
            _ => {}
        }
    }
    Some(())
}

fn split_top_comma(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => return Some((&s[..i], &s[i + 1..])),
            _ => {}
        }
    }
    None
}

fn function<'a>(word: &'a str, prefix: &str) -> Option<&'a str> {
    word.strip_prefix(prefix)?.strip_suffix(')')
}

fn track(word: &str) -> Option<Track> {
    if let Some(args) = function(word, "minmax(") {
        let (min, max) = split_top_comma(args)?;
        return Some(Track::MinMax(breadth(min.trim())?, breadth(max.trim())?));
    }
    if let Some(args) = function(word, "fit-content(") {
        return Some(Track::Size(match breadth(args.trim())? {
            Breadth::Px(n) => Breadth::FitPx(n),
            Breadth::Rem(n) => Breadth::FitRem(n),
            Breadth::Percent(n) => Breadth::FitPercent(n),
            _ => return None,
        }));
    }
    breadth(word).map(Track::Size)
}

fn breadth(word: &str) -> Option<Breadth> {
    let word = function(word, "calc(").map_or(word, str::trim);
    let number = |word: &str| {
        word.parse::<f32>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
    };
    Some(match word {
        "auto" => Breadth::Auto,
        "min-content" => Breadth::MinContent,
        "max-content" => Breadth::MaxContent,
        "0" => Breadth::Px(0.),
        w if w.ends_with("fr") => Breadth::Fr(number(w.strip_suffix("fr")?)?),
        w if w.ends_with("rem") => Breadth::Rem(number(w.strip_suffix("rem")?)?),
        w if w.ends_with("px") => Breadth::Px(number(w.strip_suffix("px")?)?),
        w if w.ends_with('%') => {
            let percent = number(w.strip_suffix('%')?)?;
            let units = (f64::from(percent) * 100.).round();
            if units > f64::from(i32::MAX) || (units / 100.) as f32 != percent {
                return None;
            }
            Breadth::Percent(units as i32)
        }
        _ => return None,
    })
}

pub const LINK: super::GridLink = super::GridLink {
    guard_in_scope: Some(super::grid_guard_in_scope::<true>),
    configure,
    columns: |p, b| super::grid_column_count::<true>(p, b, |word| tracks(word).map(|t| t.len())),
};

pub const TERMINAL_LINK: super::GridLink = super::GridLink {
    configure: configure_terminal,
    ..LINK
};

fn configure_with(
    plan: &Plan,
    driver: Box<dyn LayoutDriver>,
    installer: fn(
        Box<dyn LayoutDriver>,
        std::collections::BTreeMap<u32, Vec<Track>>,
    ) -> Result<Box<dyn LayoutDriver>, String>,
) -> Result<Box<dyn LayoutDriver>, String> {
    let rows = plan
        .bindings
        .iter()
        .filter(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::GridTemplateColumns as u16
        })
        .flat_map(|b| super::grid_templates::<true>(plan, &b))
        .map(|(id, word)| {
            let tracks = tracks(word).ok_or("unsupported grid-template-columns value")?;
            Ok((id, tracks))
        })
        .collect::<Result<std::collections::BTreeMap<_, _>, String>>()?;
    if rows.is_empty() {
        return Ok(driver);
    }
    installer(driver, rows)
}

fn configure(plan: &Plan, driver: Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, String> {
    configure_with(plan, driver, install)
}

fn configure_terminal(
    plan: &Plan,
    driver: Box<dyn LayoutDriver>,
) -> Result<Box<dyn LayoutDriver>, String> {
    configure_with(
        plan,
        driver,
        exact_core_layout::terminal::install_grid_templates,
    )
}
