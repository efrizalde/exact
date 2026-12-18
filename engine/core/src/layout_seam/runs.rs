//! Multi-run inline paragraph run collection (`LLP 1186.005` D1, `LLP 1186.003`).
//!
//! When a `Text` / `AbsentText` paragraph mounts child `Text` runs (`text`, `strong`,
//! `em`, `time` authored in Contract), collects those runs in tree order with their
//! authoritative `ComputedStyle` (including paint-only `color` and `text-decoration`)
//! and forwards them to `LayoutDriver::set_text_runs`.
use super::*;
use alloc::string::String;

#[inline]
fn is_text_slot(kind: LayoutKind) -> bool {
    matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
}

fn run_size_points(style: &ComputedStyle) -> f32 {
    let raw = if style.text.precise_size != 0 {
        f32::from_bits(style.text.precise_size)
    } else {
        style.font_size as f32 / 64.0
    };
    if raw.is_finite() && raw > 0.0 {
        raw
    } else {
        16.0
    }
}

pub fn run_decorations(style: &ComputedStyle) -> u8 {
    #[cfg(exact_typography)]
    {
        style.effective_decoration()
    }
    #[cfg(not(exact_typography))]
    {
        style.text_decoration_line()
    }
}

#[cfg(exact_markdown_runs)]
impl crate::Turn<'_> {
    pub fn set_markdown(&mut self, id: SlotId, enabled: bool) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if !is_text_slot(row.kind) || row.markdown == enabled {
                return Ok(());
            }
            s.layout.edit(id, &mut s.scratch.journal)?.markdown = enabled;
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_markdown(id, enabled)?;
            }
            if enabled || s.layout.paragraph_root(id) != Some(id) {
                s.layout
                    .sync_paragraph_runs(id, None, &mut s.layout_links.driver)?;
            } else if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_text_runs(id, None)?;
                s.layout.needs_flush = true;
            }
            Ok(())
        })
    }
}

impl LayoutSeam {
    fn paragraph_root(&self, mut slot: SlotId) -> Option<SlotId> {
        let row = self.rows.get(slot)?;
        if !is_text_slot(row.kind) {
            return None;
        }
        let mut root = slot;
        while let Some(parent) = self.rows.get(slot).and_then(|r| r.parent) {
            let Some(prow) = self.rows.get(parent) else {
                break;
            };
            if !is_text_slot(prow.kind) {
                break;
            }
            root = parent;
            slot = parent;
        }
        Some(root)
    }

    #[cfg(exact_markdown_runs)]
    fn read_markdown(&self, row: &LayoutRow) -> Result<Vec<OwnedTextRun>, CoreFault> {
        let style = row.style.get();
        let read = self.markdown_runs.ok_or(CoreFault::InvalidPlan)?;
        Ok(row.text.with_str(|text| {
            let source = crate::style_ir::apply_text_transform(text, style.text_transform());
            read(&source, &style)
        }))
    }

    fn collect_descendant_runs(
        &self,
        slot: SlotId,
        para_color: u32,
        out: &mut Vec<OwnedTextRun>,
    ) -> Result<(), CoreFault> {
        let mut cur = self.rows.get(slot).and_then(|r| r.first.get());
        while let Some(child) = cur {
            let Some(row) = self.rows.get(child) else {
                break;
            };
            let next = row.next;
            if is_text_slot(row.kind) {
                if row.first.is_some() {
                    self.collect_descendant_runs(child, para_color, out)?;
                } else if row.kind == LayoutKind::Text {
                    let style = row.style.get();
                    let color_rgba = if style.color != para_color {
                        style.color
                    } else {
                        0
                    };
                    #[cfg(exact_markdown_runs)]
                    if row.markdown {
                        let mut runs = self.read_markdown(row)?;
                        for run in &mut runs {
                            run.color_rgba = color_rgba;
                        }
                        out.append(&mut runs);
                        cur = next;
                        continue;
                    }
                    let size = run_size_points(&style);
                    let weight = match (style.text.weight, style.text.start.weight) {
                        (0, 0) => 400,
                        (0, start) => start,
                        (own, _) => own,
                    };
                    let mut text = String::new();
                    row.text.with_str(|s| {
                        let tr = style.text_transform();
                        if tr != 0 {
                            text.push_str(&crate::style_ir::apply_text_transform(s, tr));
                        } else {
                            text.push_str(s);
                        }
                    });
                    out.try_reserve(1)?;
                    out.push(OwnedTextRun {
                        whitespace: style.typography().whitespace,
                        text,
                        size,
                        weight,
                        face: style.text.face,
                        leading: style.text.start.line_height(size),
                        letter_spacing: f32::from_bits(style.typography().spacing),
                        color_rgba,
                        decorations: run_decorations(&style),
                    });
                }
            }
            cur = next;
        }
        Ok(())
    }

    /// Rebuilds the outermost enclosing text paragraph's `OwnedTextRun` list when
    /// `slot` participates in a nested multi-run paragraph. O(1) no-op on ordinary
    /// single-run text nodes and non-text containers.
    pub(super) fn sync_paragraph_runs(
        &mut self,
        slot: SlotId,
        was_child_of: Option<SlotId>,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let Some(para) = was_child_of
            .and_then(|p| self.paragraph_root(p))
            .or_else(|| self.paragraph_root(slot))
        else {
            return Ok(());
        };
        let Some(prow) = self.rows.get(para) else {
            return Ok(());
        };
        #[cfg(exact_markdown_runs)]
        if prow.markdown && prow.first.is_none() {
            if let Some(d) = driver.as_mut() {
                let runs = self.read_markdown(prow)?;
                d.set_text_runs(para, Some(runs.into_boxed_slice()))?;
                self.needs_flush = true;
            }
            return Ok(());
        }
        // Fast path: plain single-run text with no children and not recovering from child unmount.
        if prow.first.is_none() && was_child_of.is_none() {
            return Ok(());
        }
        let para_color = prow.style.get().color;
        let mut runs = Vec::new();
        if prow.first.is_some() {
            self.collect_descendant_runs(para, para_color, &mut runs)?;
        }
        let payload = (!runs.is_empty()).then(|| runs.into_boxed_slice());
        if let Some(d) = driver.as_mut() {
            d.set_text_runs(para, payload)?;
        }
        self.needs_flush = true;
        Ok(())
    }
}

// The native measure callback takes one whitespace mode per paragraph. Resolve
// its runs here on Tier 1, leaving source strings and Tier 2 offsets intact.
#[cfg(exact_host_appkit)]
pub(super) fn mac_measure_text(
    runs: &[OwnedTextRun],
    mut paragraph: crate::style_ir::TypographyRows,
) -> (crate::style_ir::TypographyRows, Vec<String>) {
    const PRE_WRAP: u8 = 1;
    const PRE_LINE: u8 = 3;
    if !runs
        .iter()
        .any(|r| r.text.bytes().any(|b| b.is_ascii_whitespace()))
    {
        return (paragraph, Vec::new());
    }
    let mut result: Vec<String> = Vec::with_capacity(runs.len());
    let mut pending: Option<usize> = None;
    let mut after_cr = false;
    let mut at_start = true;
    for (i, run) in runs.iter().enumerate() {
        let preserve = matches!(run.whitespace, WHITE_SPACE_PRE | PRE_WRAP);
        let lines = preserve || run.whitespace == PRE_LINE;
        result.push(String::with_capacity(run.text.len()));
        for ch in run.text.chars() {
            let pair = after_cr && ch == '\n';
            after_cr = ch == '\r';
            if pair {
                continue;
            }
            if lines && matches!(ch, '\r' | '\n') {
                pending = None;
                result[i].push('\n');
                at_start = true;
            } else if !preserve && ch.is_ascii_whitespace() {
                if !at_start {
                    pending.get_or_insert(i);
                }
            } else {
                if let Some(previous) = pending.take() {
                    result[previous].push(' ');
                }
                result[i].push(ch);
                at_start = false;
            }
        }
    }
    // Keep the paragraph's wrapping and clamp, but never trim a run again.
    if paragraph.whitespace == WHITE_SPACE_NOWRAP {
        paragraph.clamp = 1;
    }
    paragraph.whitespace = match paragraph.whitespace {
        WHITE_SPACE_NOWRAP | WHITE_SPACE_PRE => WHITE_SPACE_PRE,
        _ => PRE_WRAP,
    };
    (paragraph, result)
}
