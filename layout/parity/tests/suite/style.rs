use exact_layout::*;
use exact_layout_grid::{GridLineNames, MAX_GRID_TRACKS};

#[path = "effects.rs"]
mod effects;
#[path = "length_math.rs"]
mod length_math;

pub type Missing = &'static str;

pub fn unit(value: f32) -> LayoutUnit {
    LayoutUnit::from_f32(value, Rounding::Trunc).unwrap()
}

macro_rules! keyword {
    ($value:expr, $ty:ident, $($key:literal => $variant:ident),+ ) => {
        match $value {
            $($key => $ty::$variant,)+
            _ => return Err("alignment-keyword"),
        }
    };
}

fn number(v: &str) -> f32 {
    v.trim_end_matches("px").parse().unwrap()
}

fn length(v: &str, table: &mut CalcTable, zoom: f32) -> Result<LengthValue, Missing> {
    if ["calc(", "min(", "max(", "clamp("]
        .iter()
        .any(|prefix| v.starts_with(prefix))
    {
        return Ok(LengthValue::Calc(
            table.insert_value(length_math::calculation(v, zoom)?),
        ));
    }
    Ok(if v == "auto" {
        LengthValue::Auto
    } else if let Some(p) = v.strip_suffix('%') {
        LengthValue::AuthoredPercent(p.parse()?)
    } else if let Ok(n) = v.trim_end_matches("px").parse::<f32>() {
        LengthValue::Px(n * zoom)
    } else if v.contains('(') {
        return Err("calc");
    } else {
        return Err("keyword-size");
    })
}

/// A padding length: a calculated one that can be negative is held at zero
/// (CSS Values 4 §10.12), as `max(0px, value)`; margins and insets keep
/// their sign.
fn padding_length(v: &str, table: &mut CalcTable, zoom: f32) -> Result<LengthValue, Missing> {
    use exact_layout::{CalcExpression, CalcFunction, CalcValue};
    if !["calc(", "min(", "max(", "clamp("]
        .iter()
        .any(|prefix| v.starts_with(prefix))
    {
        return length(v, table, zoom);
    }
    let value = length_math::calculation(v, zoom)?;
    let signed = match &value {
        CalcValue::Linear(e) => e.px < 0. || e.fraction < 0. || e.percent.fraction() < 0.,
        CalcValue::Compare(_) | CalcValue::Number(_) => true,
    };
    let value = if signed {
        CalcValue::compare(
            CalcFunction::Max,
            vec![CalcExpression::default().into(), value],
        )?
    } else {
        value
    };
    Ok(LengthValue::Calc(table.insert_value(value)))
}

fn tracks(v: &str, table: &mut CalcTable) -> Result<Vec<GridTrackSize>, Missing> {
    track_list(v, table, None)
}

fn track_list(
    v: &str,
    table: &mut CalcTable,
    mut auto_repeat: Option<&mut Option<GridAutoRepeat>>,
) -> Result<Vec<GridTrackSize>, Missing> {
    if v == "none" {
        return Ok(vec![]);
    }
    let mut depth = 0;
    let words = v.split(|c: char| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => (),
        }
        depth == 0 && c.is_whitespace()
    });
    let mut tracks_out = Vec::new();
    for word in words.filter(|w| !w.is_empty()) {
        if let Some(body) = word
            .strip_prefix("repeat(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let (count, list) = body.split_once(',').expect("repeat count and list");
            let repeated = tracks(list.trim(), table)?;
            let count = count.trim();
            if matches!(count, "auto-fill" | "auto-fit") {
                let slot = auto_repeat.as_deref_mut().ok_or("grid-auto-repeat")?;
                if slot.is_some() || repeated.is_empty() {
                    return Err("grid-auto-repeat");
                }
                *slot = Some(GridAutoRepeat {
                    at: tracks_out.len(),
                    tracks: repeated,
                    fit: count == "auto-fit",
                });
                continue;
            }
            let count = count.parse::<usize>().map_err(|_| "grid-auto-repeat")?;
            if repeated.len().saturating_mul(count) > MAX_GRID_TRACKS - tracks_out.len() {
                return Err("grid-track-limit");
            }
            for _ in 0..count {
                tracks_out.extend_from_slice(&repeated);
            }
        } else {
            if tracks_out.len() == MAX_GRID_TRACKS {
                return Err("grid-track-limit");
            }
            tracks_out.push(track(word, table)?);
        }
    }
    Ok(tracks_out)
}
fn track(w: &str, table: &mut CalcTable) -> Result<GridTrackSize, Missing> {
    Ok(match w {
        "auto" => GridTrackSize::Auto,
        "min-content" => GridTrackSize::MinContent,
        "max-content" => GridTrackSize::MaxContent,
        _ if w.starts_with("fit-content(") => return Err("grid-fit-content-track"),
        _ if w.starts_with("minmax(") => {
            let (lo, hi) = track_pair(&w[7..w.len() - 1])?;
            GridTrackSize::MinMax(Box::new((
                track(lo.trim(), table)?,
                track(hi.trim(), table)?,
            )))
        }
        _ if w.ends_with("fr") => GridTrackSize::Fr(number(w.trim_end_matches("fr"))),
        _ => GridTrackSize::Length(length(w, table, 1.)?),
    })
}

fn track_pair(value: &str) -> Result<(&str, &str), Missing> {
    let mut depth = 0;
    for (index, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => return Ok((&value[..index], &value[index + 1..])),
            _ => (),
        }
    }
    Err("grid-track")
}

fn side(v: &str) -> Option<usize> {
    ["top", "right", "bottom", "left"]
        .iter()
        .position(|&s| s == v)
}

fn grid(display: Display) -> bool {
    matches!(display, Display::Grid | Display::InlineGrid)
}

fn grid_line(value: &str, names: Option<&GridLineNames>, end: bool) -> Result<GridLine, Missing> {
    let value = value.trim();
    if value == "auto" {
        return Ok(GridLine::Auto);
    }
    if let Some(span) = value.strip_prefix("span ") {
        return span
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .map(GridLine::Span)
            .ok_or("grid-placement-from-style");
    }
    if let Ok(line) = value.parse::<i32>() {
        return (line != 0)
            .then_some(GridLine::Line(line))
            .ok_or("grid-placement-from-style");
    }
    // A start edge prefers `name-start`, an end edge `name-end` (CSS Grid 2
    // §8.3.1), as the corpus resolves them.
    names.map_or(Err("grid-placement-from-style"), |names| {
        names.resolve_edge(value, end)
    })
}

fn grid_alignment(value: &str) -> Result<GridAlignment, Missing> {
    let safe = value.starts_with("safe ");
    let value = value
        .strip_prefix("safe ")
        .or_else(|| value.strip_prefix("unsafe "))
        .unwrap_or(value);
    let align = match value {
        "self-start" => return Ok(GridAlignment::SelfStart { safe }),
        "self-end" => return Ok(GridAlignment::SelfEnd { safe }),
        "left" => return Ok(GridAlignment::Left { safe }),
        "right" => return Ok(GridAlignment::Right { safe }),
        _ => {
            keyword!(value,AlignSelf,"auto"=>Auto,"normal"=>Normal,"stretch"=>Stretch,"start"=>Start,"end"=>End,"flex-start"=>FlexStart,"flex-end"=>FlexEnd,"center"=>Center,"baseline"=>Baseline,"first baseline"=>Baseline,"last baseline"=>LastBaseline)
        }
    };
    Ok(if safe {
        GridAlignment::Safe(align)
    } else {
        GridAlignment::Standard(align)
    })
}

pub struct Computed {
    pub web_limit: Option<std::num::NonZeroU32>,
    pub paragraph_limit: Option<std::num::NonZeroU32>,
    pub style: BoxStyle,
    pub text: TextStyle,
    containing_effect: bool,
    named_lines: [Option<GridLineNames>; 2],
    self_aligned_items: Option<bool>,
}

pub fn compute(
    css: &str,
    parent: Option<&Computed>,
    table: &mut CalcTable,
) -> Result<Computed, Missing> {
    compute_for_node(css, parent, table, [Overflow::Visible; 2])
}

/// The user-agent sheet's physical `overflow-x` and `overflow-y` for a node
/// kind: a ScrollView scrolls vertically, and an embedded SVG hides both
/// axes (SVG 2 §6.8). The author's declaration replaces either axis.
pub fn default_overflow(kind: &str) -> [Overflow; 2] {
    match kind {
        "ScrollView" => [Overflow::Visible, Overflow::Auto],
        "Svg" => [Overflow::Hidden; 2],
        _ => [Overflow::Visible; 2],
    }
}

pub fn compute_for_node(
    css: &str,
    parent: Option<&Computed>,
    table: &mut CalcTable,
    default_overflow: [Overflow; 2],
) -> Result<Computed, Missing> {
    compute_for_node_with_columns(css, parent, table, default_overflow, false, None)
}

pub fn compute_for_node_with_columns(
    css: &str,
    parent: Option<&Computed>,
    table: &mut CalcTable,
    default_overflow: [Overflow; 2],
    allow_columns: bool,
    embedded_zoom: Option<f32>,
) -> Result<Computed, Missing> {
    let zoom = embedded_zoom.unwrap_or(1.);
    let mut s = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let mut t = TextStyle::default();
    if let Some(p) = parent {
        s.writing = p.style.writing;
        s.text_orientation = p.style.text_orientation;
        t = p.text.clone();
    }
    let mut widths = [3.; 4];
    let mut painted = [false; 4];
    let mut columns = [false; 2];
    let mut paragraph_limit = None;
    let (mut legacy_box, mut vertical, mut web_limit) = (false, false, None);
    let mut justify_items = "normal";
    let mut justify_self = "auto";
    let mut align_self = "auto";
    let mut align_items = "normal";
    let mut named_lines = [None, None];
    let mut grid_placement = [["auto"; 2]; 2];
    let mut physical_overflow = [None; 2];
    let mut effects = [None; 6];
    for declaration in css.split(';').filter(|d| !d.is_empty()) {
        let (name, v) = declaration
            .split_once(':')
            .expect("malformed CSS declaration");
        match name {
            "display" => {
                legacy_box = v == "-webkit-box";
                s.display = match v {
                    "block" | "-webkit-box" => Display::Block,
                    "inline" => Display::Inline,
                    "inline-block" => Display::InlineBlock,
                    "flex" => Display::Flex,
                    "inline-flex" => Display::InlineFlex,
                    "grid" => Display::Grid,
                    "inline-grid" => Display::InlineGrid,
                    "contents" => Display::Contents,
                    "none" => Display::None,
                    "table" | "inline-table" => return Err("table"),
                    "flow-root" if parent.is_none() => Display::Block,
                    "flow-root" => return Err("flow-root"),
                    _ => panic!("unrecognized display {v}"),
                }
            }
            "width" | "height" => s.size[usize::from(name == "height")] = length(v, table, zoom)?,
            "min-width" | "min-height" => {
                s.min_size[usize::from(name == "min-height")] = length(v, table, zoom)?
            }
            "max-width" | "max-height" => {
                s.max_size[usize::from(name == "max-height")] = if v == "none" {
                    LengthValue::Auto
                } else {
                    length(v, table, zoom)?
                }
            }
            "position" => {
                s.position = match v {
                    "relative" => Position::Relative,
                    "static" => Position::Static,
                    "absolute" => Position::Absolute,
                    "fixed" => Position::Fixed,
                    "sticky" => Position::Sticky,
                    _ => panic!("position {v}"),
                }
            }
            "float" => {
                s.float = keyword!(v,FloatSide,"none"=>None,"left"=>Left,"right"=>Right,"inline-start"=>InlineStart,"inline-end"=>InlineEnd)
            }
            "box-sizing" => {
                s.box_sizing =
                    keyword!(v,BoxSizing,"border-box"=>BorderBox,"content-box"=>ContentBox)
            }
            "direction" => s.writing.direction = keyword!(v,Direction,"ltr"=>Ltr,"rtl"=>Rtl),
            "text-orientation" => {
                s.text_orientation = keyword!(v,TextOrientation,"mixed"=>Mixed,"sideways"=>Sideways)
            }
            "writing-mode" => {
                s.writing.mode = keyword!(v,WritingMode,"horizontal-tb"=>HorizontalTb,"vertical-rl"=>VerticalRl,"vertical-lr"=>VerticalLr,"sideways-rl"=>SidewaysRl,"sideways-lr"=>SidewaysLr)
            }
            "aspect-ratio" => {
                let value = v.trim();
                let auto = value
                    .strip_prefix("auto ")
                    .or_else(|| value.strip_suffix(" auto"));
                s.aspect_ratio_content_box = auto.is_some();
                let v = auto.unwrap_or(value).trim();
                s.aspect_ratio = if v == "auto" {
                    None
                } else {
                    let (w, h) = v.split_once('/').unwrap_or((v, "1"));
                    Some(AspectRatio::new(number(w.trim()), number(h.trim())))
                };
            }
            "flex-direction" => {
                s.flex_direction = keyword!(v,FlexDirection,"row"=>Row,"row-reverse"=>RowReverse,"column"=>Column,"column-reverse"=>ColumnReverse)
            }
            "flex-wrap" => {
                s.flex_wrap =
                    keyword!(v,FlexWrap,"wrap"=>Wrap,"nowrap"=>Nowrap,"wrap-reverse"=>WrapReverse)
            }
            "flex-grow" => s.flex_grow = number(v),
            "flex-shrink" => s.flex_shrink = number(v),
            "flex-basis" => s.flex_basis = length(v, table, zoom)?,
            "order" => s.order = v.parse().unwrap(),
            "justify-content" => {
                s.justify_content = keyword!(v,JustifyContent,"normal"=>Normal,"stretch"=>Stretch,"start"=>Start,"end"=>End,"center"=>Center,"flex-start"=>FlexStart,"flex-end"=>FlexEnd,"space-around"=>SpaceAround,"space-evenly"=>SpaceEvenly,"space-between"=>SpaceBetween)
            }
            "align-content" => {
                s.align_content = keyword!(v,AlignContent,"normal"=>Normal,"stretch"=>Stretch,"start"=>Start,"end"=>End,"center"=>Center,"flex-start"=>FlexStart,"flex-end"=>FlexEnd,"space-around"=>SpaceAround,"space-evenly"=>SpaceEvenly,"space-between"=>SpaceBetween,"baseline"=>Baseline,"first baseline"=>Baseline,"last baseline"=>LastBaseline)
            }
            "align-items" => align_items = v,
            "align-self" => align_self = v,
            "justify-items" => justify_items = v,
            "justify-self" => justify_self = v,
            "grid-template-columns" | "grid-template-rows" => {
                let axis = usize::from(name == "grid-template-rows");
                let repeat = &mut s.grid_container.auto_repeat[axis];
                *repeat = None;
                let template;
                let v = if v.contains(['[', ']']) {
                    let (tracks, lines) = GridLineNames::split_template(v)?;
                    template = tracks;
                    named_lines[axis] = Some(lines);
                    &template
                } else {
                    named_lines[axis] = None;
                    v
                };
                let list = track_list(v, table, Some(repeat))?;
                if axis == 0 {
                    s.grid.columns = list;
                } else {
                    s.grid.rows = list;
                }
            }
            "grid-auto-columns" | "grid-auto-rows" => {
                s.grid_container.auto_tracks[usize::from(name == "grid-auto-rows")] =
                    tracks(v, table)?;
            }
            "grid-auto-flow" => {
                s.grid_container.auto_flow = GridAutoFlow::default();
                for word in v.split_whitespace() {
                    match word {
                        "row" => s.grid_container.auto_flow.axis = GridFlowAxis::Row,
                        "column" => s.grid_container.auto_flow.axis = GridFlowAxis::Column,
                        "dense" => s.grid_container.auto_flow.packing = GridPacking::Dense,
                        _ => return Err("grid-auto-flow"),
                    }
                }
            }
            "grid-column" | "grid-row" => {
                let (start, end) = v.split_once('/').unwrap_or((v, "auto"));
                grid_placement[usize::from(name == "grid-row")] = [start, end];
            }
            "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
                grid_placement[usize::from(name.starts_with("grid-row"))]
                    [usize::from(name.ends_with("-end"))] = v;
            }
            "gap" | "column-gap" => {
                s.gap[0] = length(v, table, zoom)?;
                s.column_style_mut().gap = s.gap[0];
                if name == "gap" {
                    s.gap[1] = s.gap[0];
                }
            }
            "row-gap" => s.gap[1] = length(v, table, zoom)?,
            "overflow" | "overflow-x" | "overflow-y" => {
                let o = keyword!(v,Overflow,"visible"=>Visible,"hidden"=>Hidden,"scroll"=>Scroll,"auto"=>Auto,"clip"=>Clip);
                if name != "overflow-y" {
                    physical_overflow[0] = Some(o);
                }
                if name != "overflow-x" {
                    physical_overflow[1] = Some(o);
                }
            }
            "border-width" => widths = [number(v); 4],
            "border-style" => painted = [!matches!(v, "none" | "hidden"); 4],
            "padding" => s.padding = [length(v, table, zoom)?; 4],
            "margin" => s.margin = [length(v, table, zoom)?; 4],
            "font-size" => {
                t.font.size = if allow_columns {
                    v.strip_suffix("em")
                        .map_or_else(|| number(v), |em| number(em) * t.font.size)
                } else {
                    number(v)
                }
            }
            "line-height" => {
                t.line_height = match v {
                    "normal" => None,
                    _ if v.ends_with("px") => Some(unit(number(v))),
                    _ => Some(unit(number(v) * t.font.size)),
                }
            }
            "white-space" => {
                t.white_space = keyword!(v,WhiteSpace,"normal"=>Normal,"nowrap"=>Nowrap,"pre"=>Pre,"pre-wrap"=>PreWrap,"pre-line"=>PreLine,"break-spaces"=>BreakSpaces)
            }
            "overflow-wrap" => {
                t.overflow_wrap = keyword!(v,OverflowWrap,"normal"=>Normal,"anywhere"=>Anywhere,"break-word"=>BreakWord)
            }
            "column-count" | "column-width" => {
                let width = name == "column-width";
                columns[usize::from(width)] = !matches!(v, "auto" | "0");
                if allow_columns {
                    set_column_dimension(s.column_style_mut(), v, width, table)?;
                }
            }
            "columns" if allow_columns => {
                s.column_style_mut().count = None;
                s.column_style_mut().width = None;
                for value in v.split_ascii_whitespace() {
                    if value != "auto" {
                        set_column_dimension(
                            s.column_style_mut(),
                            value,
                            value.ends_with("px"),
                            table,
                        )?;
                    }
                }
            }
            "column-fill" if allow_columns => {
                s.column_style_mut().fill = keyword!(v,ColumnFill,"auto"=>Auto,"balance"=>Balance);
            }
            "column-fill" => (),
            "transition" if matches!(v, "opacity 1s" | "color 1s") => (),
            "background" | "background-color" | "z-index" | "opacity" | "isolation" => (),
            "translate" | "transform" | "scale" | "filter" | "backdrop-filter" | "rotate" => {
                effects::Effect::parse(&mut effects, name, v)?;
            }
            _ if name.starts_with("border-radius-") => (),
            _ if name.starts_with("padding-") => {
                s.padding[side(&name[8..]).unwrap()] = padding_length(v, table, zoom)?
            }
            _ if name.starts_with("margin-") => {
                s.margin[side(&name[7..]).unwrap()] = length(v, table, zoom)?
            }
            _ if name.starts_with("border-width-") => {
                widths[side(&name[13..]).unwrap()] = number(v)
            }
            _ if name.starts_with("border-style-") => {
                painted[side(&name[13..]).unwrap()] = !matches!(v, "none" | "hidden")
            }
            _ if side(name).is_some() => s.inset[side(name).unwrap()] = length(v, table, zoom)?,
            // These constrain fragmentation only. A column count or width already
            // refuses that context, wherever it occurs in the case tree.
            "break-before" | "break-after" if allow_columns => {
                s.column_style_mut().breaks[usize::from(name == "break-after")] = keyword!(v,ColumnBreak,"auto"=>Auto,"avoid"=>Avoid,"avoid-column"=>Avoid,"column"=>Force);
            }
            "column-span" if allow_columns => s.column_style_mut().spans_all = v == "all",
            "break-inside" if allow_columns => {
                s.column_style_mut().avoid_inside = matches!(v, "avoid" | "avoid-column");
            }
            "orphans" | "widows" if allow_columns => {
                // Inherited with the text style; a count past 255 lines is
                // refused rather than clamped.
                let count = v
                    .parse::<u8>()
                    .ok()
                    .and_then(std::num::NonZeroU8::new)
                    .ok_or("line count")?;
                if name == "orphans" {
                    t.orphans = LineCount(count);
                } else {
                    t.widows = LineCount(count);
                }
            }
            "break-before" | "break-after" | "break-inside" | "widows" | "orphans" => (),
            "-webkit-box-orient" => vertical = v == "vertical",
            "-webkit-line-clamp" => web_limit = v.parse().ok(),
            "line-clamp" => {
                paragraph_limit = match v {
                    "none" | "0" => None,
                    _ => Some(v.parse().map_err(|_| "line-clamp")?),
                };
            }
            "appearance" if matches!(v, "auto" | "none") => (),
            "zoom" if embedded_zoom.is_some() => (),
            "zoom" => return Err("zoom"),
            // Areas are not lowered by this parser.
            "grid-template-areas" | "grid-area" => return Err("grid-template-areas"),
            _ => panic!("unmapped CSS declaration {declaration}"),
        }
    }
    // The translation, if set, also establishes the containing block.
    let effect = effects.into_iter().rev().flatten().next();
    let ancestor_effect = parent.is_some_and(|p| p.containing_effect);
    if ancestor_effect && s.position == Position::Fixed {
        return Err("fixed-in-effect-containing-block");
    }
    if let Some(effect) = effect {
        if matches!(s.display, Display::Inline | Display::Contents) {
            return Err("effect-inline-geometry");
        }
        effect.lower(&mut s)?;
    }
    let grid_child = parent.is_some_and(|p| grid(p.style.display));
    let mut self_aligned_items = None;
    if grid(s.display) {
        s.grid_container.justify_items = grid_alignment(justify_items)?;
        s.grid_container.align_items = grid_alignment(align_items)?;
    } else if matches!(s.display, Display::Flex | Display::InlineFlex)
        && matches!(align_items, "self-start" | "self-end")
    {
        self_aligned_items = Some(align_items == "self-start");
    } else {
        s.align_items = keyword!(align_items,AlignItems,"normal"=>Normal,"stretch"=>Stretch,"start"=>Start,"end"=>End,"center"=>Center,"flex-start"=>FlexStart,"flex-end"=>FlexEnd,"baseline"=>Baseline,"first baseline"=>Baseline,"last baseline"=>LastBaseline);
    }
    if grid_child {
        s.grid_item.justify_self = grid_alignment(justify_self)?;
        s.grid_item.align_self = grid_alignment(align_self)?;
        let parent = parent.unwrap();
        for (axis, (out, [start, end])) in s
            .grid_item
            .placement
            .iter_mut()
            .zip(grid_placement)
            .enumerate()
        {
            let names = parent.named_lines[axis].as_ref();
            *out = [
                grid_line(start, names, false)?,
                grid_line(end, names, true)?,
            ];
        }
    } else {
        let self_edge = parent
            .filter(|p| matches!(p.style.display, Display::Flex | Display::InlineFlex))
            .and_then(|p| {
                let start = match align_self {
                    "auto" => p.self_aligned_items?,
                    "self-start" => true,
                    "self-end" => false,
                    _ => return None,
                };
                let axis = if matches!(
                    p.style.flex_direction,
                    FlexDirection::Column | FlexDirection::ColumnReverse
                ) {
                    0
                } else {
                    1
                };
                let physical = axis ^ usize::from(p.style.writing.mode.is_vertical());
                let reverse = p.style.writing.reversed_physical_axes()[physical]
                    != s.writing.reversed_physical_axes()[physical];
                Some(if start ^ reverse {
                    AlignSelf::Start
                } else {
                    AlignSelf::End
                })
            });
        s.align_self = if let Some(edge) = self_edge {
            edge
        } else {
            keyword!(align_self,AlignSelf,"auto"=>Auto,"normal"=>Normal,"stretch"=>Stretch,"start"=>Start,"end"=>End,"center"=>Center,"flex-start"=>FlexStart,"flex-end"=>FlexEnd,"baseline"=>Baseline,"first baseline"=>Baseline,"last baseline"=>LastBaseline)
        };
    }
    if !allow_columns && s.display == Display::Block && columns.into_iter().any(|active| active) {
        return Err("multicol");
    }
    // Block containers align their in-flow block-level children inline
    // (CSS Box Alignment 3 §6.1); `legacy` inheritance and positioned boxes
    // are refused.
    if matches!(
        s.display,
        Display::Block | Display::FlowRoot | Display::InlineBlock
    ) {
        if justify_items.contains("legacy") {
            return Err("justify-items-legacy");
        }
        s.grid_container.justify_items = grid_alignment(justify_items)?;
    }
    let block_parent = parent.filter(|p| {
        matches!(
            p.style.display,
            Display::Block | Display::FlowRoot | Display::InlineBlock
        )
    });
    if let Some(p) = block_parent {
        s.grid_item.justify_self = grid_alignment(justify_self)?;
        // A positioned box's own `align-self` reaches the block frame, which
        // refuses it by name.
        s.grid_item.align_self = grid_alignment(align_self)?;
        let resolved = if justify_self == "auto" {
            p.style.grid_container.justify_items
        } else {
            s.grid_item.justify_self
        };
        let aligned = !matches!(
            resolved,
            GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch)
        );
        // A fixed box's static parent need not be its containing block's
        // descendant in the way the static rectangle assumes.
        if aligned && s.position == Position::Fixed {
            return Err("justify-self-positioned");
        }
    }
    if s.grid.columns.len() > MAX_GRID_TRACKS || s.grid.rows.len() > MAX_GRID_TRACKS {
        return Err("grid-track-limit");
    }
    // The defaults are physical; fill the physical pair before mapping it
    // to logical axes.
    let physical = Overflow::computed_pair([
        physical_overflow[0].unwrap_or(default_overflow[0]),
        physical_overflow[1].unwrap_or(default_overflow[1]),
    ]);
    let inline = usize::from(s.writing.mode != WritingMode::HorizontalTb);
    if inline == 1 {
        s.size.swap(0, 1);
        s.min_size.swap(0, 1);
        s.max_size.swap(0, 1);
    }
    s.overflow = [physical[inline], physical[1 - inline]];
    let [top, right, bottom, left] = std::array::from_fn(|i| {
        let width = if painted[i] { widths[i] * zoom } else { 0. };
        // At scale one a positive embedded-frame border snaps to at least
        // one device pixel, down to an integer above it (CSS Values 4 §5).
        unit(if embedded_zoom.is_some() && width > 0. {
            width.floor().max(1.)
        } else {
            width
        })
    });
    s.border = LayoutSides {
        top,
        right,
        bottom,
        left,
    };
    Ok(Computed {
        web_limit: web_limit.filter(|_| legacy_box && vertical && !s.establishes_columns()),
        paragraph_limit,
        style: s,
        text: t,
        containing_effect: ancestor_effect || effect.is_some(),
        named_lines,
        self_aligned_items,
    })
}

fn set_column_dimension(
    style: &mut ColumnStyle,
    value: &str,
    width: bool,
    table: &mut CalcTable,
) -> Result<(), Missing> {
    if width {
        style.width =
            resolve_length(length(value, table, 1.)?, None, table).map_err(|_| "column-width")?;
    } else {
        style.count = match value {
            "auto" | "0" => None,
            _ => Some(value.parse().map_err(|_| "column-count")?),
        };
    }
    Ok(())
}
