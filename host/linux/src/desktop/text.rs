//! One Pango attribute mapping for measured runs on the worker and labels on GTK.
use super::*;
use exact_core_engine::{ParagraphFacts, TerminalNodeMeta};
use exact_scene::{
    text::{AxisOffer, Measurement, Paragraph, ResolvedStyle, StyledPlatform, WhiteSpace},
    Metrics, Role, Text,
};

const SCALE: f32 = pango::SCALE as f32;
fn units(px: f32) -> i32 {
    (px * SCALE).round() as i32
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Run {
    end: u32,
    face: ParagraphFacts,
    italic: bool,
    decoration: u8,
    ink: Option<u32>,
}

impl Run {
    fn apply(&self, attrs: &pango::AttrList, from: u32) {
        let add = |mut attr: pango::Attribute| {
            attr.set_start_index(from);
            attr.set_end_index(self.end);
            attrs.insert(attr);
        };
        let f = self.face;
        if f.size > 0. {
            add(pango::AttrSize::new_size_absolute(units(f.size)).into());
        }
        if let Some(family) = match f.family {
            3 | 4 => Some("serif"),
            5 | 6 => Some("monospace"),
            1 | 2 => Some("sans-serif"),
            _ => None,
        } {
            add(pango::AttrString::new_family(family).into());
        }
        if f.weight > 0 {
            use pango::Weight::*;
            let weight = match f.weight {
                1..=149 => Thin,
                150..=249 => Ultralight,
                250..=349 => Light,
                350..=449 => Normal,
                450..=549 => Medium,
                550..=649 => Semibold,
                650..=749 => Bold,
                750..=849 => Ultrabold,
                _ => Heavy,
            };
            add(pango::AttrInt::new_weight(weight).into());
        }
        if self.italic {
            add(pango::AttrInt::new_style(pango::Style::Italic).into());
        }
        if f.spacing != 0. {
            add(pango::AttrInt::new_letter_spacing(units(f.spacing)).into());
        }
        if let Some(height) = f.line_height {
            add(pango::AttrInt::new_line_height_absolute(units(height)).into());
        }
        if f.numeric != 0 {
            add(pango::AttrFontFeatures::new("tnum=1").into());
        }
        if self.decoration & 1 != 0 {
            add(pango::AttrInt::new_underline(pango::Underline::Single).into());
        }
        if self.decoration & 2 != 0 {
            add(pango::AttrInt::new_strikethrough(true).into());
        }
        if let Some(rgba) = self.ink {
            let channel = |shift: u32| (((rgba >> shift) & 255) * 257) as u16;
            add(pango::AttrColor::new_foreground(channel(24), channel(16), channel(8)).into());
            add(pango::AttrInt::new_foreground_alpha(channel(0)).into());
        }
    }
}

pub(super) struct Font {
    pub row: f32,
    pub round: bool,
    pub description: String,
}

type LabelKey = (u32, u32, Paragraph, ResolvedStyle);

struct Intrinsic {
    key: Rc<LabelKey>,
    widths: [Option<Metrics>; 2],
}

#[derive(Default)]
struct Labels {
    last: Option<Rc<LabelKey>>,
    pages: [HashMap<Box<str>, Intrinsic>; 2],
}

pub(super) struct Measurer {
    labels: Option<Box<RefCell<Labels>>>,
    context: pango::Context,
    row: f32,
}

pub(super) fn theme_row(boxes_only: bool) -> f32 {
    // Only text, fields and symbols use the theme's row height.
    if boxes_only {
        return 0.;
    }
    let vertical = gtk4::Orientation::Vertical;
    let row = Button::with_label("M")
        .measure(vertical, -1)
        .0
        .max(Entry::new().measure(vertical, -1).0);
    row as f32
}

impl Font {
    pub(super) fn prepare(&self, plan: &exact_plan::Plan) -> Option<Measurer> {
        use exact_schema::NodeType;
        plan.nodes
            .iter()
            .any(|node| {
                matches!(
                    NodeType::from_wire(node.node_type),
                    Some(NodeType::Text | NodeType::TextInput)
                )
            })
            .then(|| {
                let mut measure = self.measurer();
                if exact_core_plan::lists::uses_window(plan) {
                    measure.labels = Some(Box::default());
                }
                if let Some(face) = measure.context.font_description() {
                    let _ = measure.context.load_font(&face);
                }
                measure
            })
    }

    pub fn measurer(&self) -> Measurer {
        let context = pangocairo::FontMap::new().create_context();
        context.set_round_glyph_positions(self.round);
        context.set_font_description(Some(&pango::FontDescription::from_string(
            &self.description,
        )));
        Measurer {
            labels: None,
            context,
            row: self.row,
        }
    }
}

// Find the narrowest whole-pixel measure with the same number of lines.
fn balanced(layout: &pango::Layout, width: i32) -> i32 {
    let count = layout.line_count();
    if !(2..=6).contains(&count) || layout.text().contains('\n') {
        return width;
    }
    let (mut low, mut high) = (1, width);
    while low < high {
        let mid = low + (high - low) / 2;
        layout.set_width(units(mid as f32));
        if layout.line_count() > count {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    layout.set_width(units(high as f32));
    high
}

impl StyledPlatform for Measurer {
    fn measure(&self, m: &Measurement<'_>) -> Metrics {
        self.label(m, || {
            self.layout(m, (1.5 * m.paragraph.strut.font_size).ceil().min(self.row))
        })
    }
    fn measure_field(&self, m: &Measurement<'_>) -> Metrics {
        self.layout(m, self.row)
    }
}

impl Measurer {
    // A virtual list can remount a caption on a different node. Keep its
    // intrinsic measurements on this worker, independent of node identity.
    fn label(&self, m: &Measurement<'_>, shape: impl FnOnce() -> Metrics) -> Metrics {
        let (Some(labels), [run]) = (&self.labels, m.runs) else {
            return shape();
        };
        let width = match m.width {
            AxisOffer::MaxContent => 0,
            AxisOffer::MinContent => 1,
            AxisOffer::Definite(_) => return shape(),
        };
        if run.text.len() > 128
            || run.inline.is_some()
            || !run.edges.is_empty()
            || m.height != AxisOffer::MaxContent
            || !m.exclusions.is_empty()
            || m.atoms != Default::default()
        {
            return shape();
        }
        let key = (
            self.context.serial(),
            self.context.font_map().map_or(0, |map| map.serial()),
            m.paragraph,
            run.style,
        );
        let Labels { last, pages } = &mut *labels.borrow_mut();
        let text = run.text.as_ref();
        // Adjacent rows usually share typography. A different style on the
        // next row must not evict measurements for the rest of the list.
        let mut fresh = || {
            if last.as_deref() != Some(&key) {
                *last = Some(Rc::new(key));
            }
            Intrinsic {
                key: last.as_ref().unwrap().clone(),
                widths: [None; 2],
            }
        };
        let entry = if let Some(entry) = pages.iter_mut().find_map(|p| p.get_mut(text)) {
            if *entry.key != key {
                *entry = fresh();
            }
            entry
        } else {
            // Drop the older half together so a reversal at the limit stays warm.
            if pages[0].len() == 512 {
                pages.swap(0, 1);
                pages[0].clear();
            }
            pages[0].entry(text.into()).or_insert_with(fresh)
        };
        *entry.widths[width].get_or_insert_with(shape)
    }

    fn layout(&self, m: &Measurement<'_>, minimum: f32) -> Metrics {
        let p = m.paragraph;
        let layout = pango::Layout::new(&self.context);
        let attrs = pango::AttrList::new();
        let mut text = String::new();
        let mut spacing = 0.0_f32;
        for run in m.runs {
            let start = text.len() as u32;
            text.push_str(&run.text);
            let s = run.style;
            spacing = spacing.max(s.letter_spacing);
            Run {
                end: text.len() as u32,
                face: ParagraphFacts {
                    size: s.font_size,
                    family: s.font_family,
                    weight: s.font_weight,
                    line_height: s.line_height,
                    spacing: s.letter_spacing,
                    numeric: s.font_variant_numeric,
                    ..Default::default()
                },
                italic: s.font_style as u8 != 0,
                ..Default::default()
            }
            .apply(&attrs, start);
        }
        layout.set_text(&text);
        layout.set_attributes(Some(&attrs));
        let wrap = !matches!(p.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre);
        if wrap {
            match m.width {
                AxisOffer::Definite(w) => {
                    layout.set_wrap(pango::WrapMode::WordChar);
                    layout.set_width(units(w.max(1.)));
                    if p.text_wrap_style as u8 != 0 {
                        balanced(&layout, w.ceil() as i32);
                    }
                }
                AxisOffer::MinContent => layout.set_width(1),
                AxisOffer::MaxContent => {}
            }
        }
        if p.line_clamp > 0 {
            layout.set_height(-(p.line_clamp.min(i32::MAX as u32) as i32));
            layout.set_ellipsize(pango::EllipsizeMode::End);
        }
        let (_, h) = layout.pixel_size();
        let mut w = (layout.size().0 as f32 / SCALE).ceil();
        let mut height = h as f32;
        if p.strut.line_height.is_none() && layout.line_count() <= 1 {
            height = height.max(minimum);
        }
        let baseline =
            (layout.baseline() as f32 / SCALE + (height - h as f32) / 2.).clamp(0., height);
        // Pango can omit the outer letter spacing from the reported width
        // and still count it when deciding where to break the line.
        if wrap && spacing > 0. && p.line_clamp == 0 {
            let limit = match layout.width() {
                -1 => f32::INFINITY,
                px => px as f32 / SCALE,
            };
            if w < limit {
                let lines = layout.line_count();
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_width(units(w));
                if layout.line_count() > lines {
                    w = (w + spacing).min(limit).ceil();
                }
            }
        }
        Metrics::new(w, height, baseline)
    }
}

fn append(text: &mut String, raw: &str, space: u8) {
    if matches!(space, 2 | 3) {
        text.push_str(raw);
        return;
    }
    for ch in raw.chars() {
        if !ch.is_ascii_whitespace() || (ch == '\n' && space == 4) {
            text.push(ch);
        } else if !text.is_empty() && !text.ends_with([' ', '\n']) {
            text.push(' ');
        }
    }
}

pub(super) fn runs(
    scene: &exact_scene::Snapshot,
    companion: &exact_core_engine::TerminalCompanion,
    palette: crate::paint::Palette,
    node: u32,
    title: &mut String,
) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut first = Some((node, palette));
    let mut stack = Vec::new();
    while let Some((id, inherited)) = first.take().or_else(|| stack.pop()) {
        let Some(item) = scene.item(id) else { continue };
        let palette = inherited.enter(companion, id);
        stack.extend(item.children.iter().rev().map(|&id| (id, palette)));
        let Some((_, raw)) = scene.row::<Text>(id) else {
            continue;
        };
        let Some(m) = companion.nodes.get(&id) else {
            continue;
        };
        if id == node && item.children.is_empty() && raw.len() <= 128 {
            title.reserve(raw.len());
            runs.reserve_exact(1);
        }
        append(title, raw, m.white_space);
        runs.push(from_meta(
            m,
            title.len() as u32,
            palette.text_ink(scene, id),
        ));
    }
    let space = companion.nodes.get(&node).map(|m| m.white_space);
    if !matches!(space, Some(2 | 3)) {
        title.truncate(title.trim_end_matches(' ').len());
    }
    runs
}

fn from_meta(m: &TerminalNodeMeta, end: u32, ink: Option<u32>) -> Run {
    let mut face = m.paragraph.unwrap_or_default();
    if m.semantic_tag.as_deref() == Some("strong") && face.weight == 0 {
        face.weight = 700;
    }
    Run {
        end,
        face,
        italic: m.font_slant != 0 || m.semantic_tag.as_deref() == Some("em"),
        decoration: m.text_decoration_line,
        ink,
    }
}

pub(super) fn attrs(c: &Control) -> pango::AttrList {
    let attrs = pango::AttrList::new();
    let mut start = 0;
    for run in &c.runs {
        run.apply(&attrs, start);
        start = run.end;
    }
    if c.runs.is_empty() {
        let mut run = from_meta(&c.meta, u32::MAX, c.ink);
        run.face.size = c.font.unwrap_or_default();
        if let Some(style) = c.style {
            run.face.weight = style.weight as u16;
        }
        run.apply(&attrs, 0);
    }
    if c.role == Role::Link {
        attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
    }
    attrs
}

pub(super) fn apply(label: &Label, c: &Control) {
    let attrs = attrs(c);
    if label.attributes().as_ref() != Some(&attrs) {
        label.set_attributes(Some(&attrs));
    }
    if c.kind != Kind::Text {
        return;
    }
    let face = c.meta.paragraph.unwrap_or_default();
    let wrap = !matches!(c.meta.white_space, 1 | 2);
    label.set_wrap(wrap);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label.set_lines(if face.clamp == 0 {
        -1
    } else {
        face.clamp.min(i32::MAX as u32) as i32
    });
    label.set_ellipsize(if face.clamp != 0 || !wrap {
        pango::EllipsizeMode::End
    } else {
        pango::EllipsizeMode::None
    });
    label.set_max_width_chars(1);
    label.set_selectable(!c.meta.pointer_ignored);
    // A selectable label can trap Tab even when its focusable flag is off.
    label.set_can_focus(false);
    let alignment = c.style.map_or(0, |s| s.alignment);
    label.set_xalign(crate::font::xalign(alignment, face.rtl == Some(true)));
    if face.balance {
        let layout = label.layout().copy();
        layout.set_width(units(c.rect.w as f32));
        label.set_width_request(balanced(&layout, c.rect.w));
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/text.rs"]
mod tests;
