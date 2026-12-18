//! AppKit measures and displays the same resolved Markdown runs (LLP 1186.005 D1).
use exact_core::layout_seam::{font_size, run_decorations, LayoutKind, OwnedTextRun};
use exact_core::style_ir::ComputedStyle;

pub(crate) fn runs(text: &str, style: &ComputedStyle) -> Vec<OwnedTextRun> {
    styled(exact_markdown::pieces(text), style)
}

fn styled(pieces: Vec<exact_markdown::Piece>, style: &ComputedStyle) -> Vec<OwnedTextRun> {
    let font = font_size(LayoutKind::Text, style);
    let typography = style.typography();
    let authored = exact_schema::WhiteSpace::from_wire(typography.whitespace).unwrap_or_default();
    let whitespace = crate::viewport::text_white_space(false, true, authored) as u8;
    let decorations = run_decorations(style);
    pieces
        .into_iter()
        .map(|piece| {
            let mut face = font.face;
            if piece.mono {
                face.family = 6;
            }
            if piece.italic {
                face.slant = 1;
            }
            OwnedTextRun {
                text: piece.text,
                // Match the minimum point size in resolveMacFont.
                size: (font.points() * piece.scale).max(1.0),
                weight: if piece.weight == 0 {
                    font.weight
                } else {
                    piece.weight
                },
                face,
                leading: font.leading(),
                whitespace,
                letter_spacing: f32::from_bits(typography.spacing),
                decorations: decorations | if piece.strike { 2 } else { 0 },
                color_rgba: 0,
            }
        })
        .collect()
}

pub(crate) fn publish(
    pieces: Vec<exact_markdown::Piece>,
    core: &exact_core::CoreSession,
    id: exact_core::SlotId,
    node: u32,
    sides: &mut exact_scene::Sides,
) -> Result<String, &'static str> {
    use exact_scene::MarkdownRun as Span;
    let style = core
        .computed_style(id)
        .ok_or("missing Markdown text style")?;
    let hyphens = crate::viewport::paragraph_hyphens(style.typography().hyphens);
    let mut text = String::new();
    let mut wire = Vec::new();
    for run in styled(pieces, &style) {
        let shown = hyphens.shown(run.text.into());
        if shown.is_empty() {
            continue;
        }
        let length = u32::try_from(shown.encode_utf16().count())
            .map_err(|_| "shorten the Markdown text to fit a scene range")?;
        let mut bytes = [0; Span::LAYOUT_SIZE];
        for (offset, value) in [
            (Span::OFFSET_LENGTH, length),
            (Span::OFFSET_SIZE, run.size.to_bits()),
            (Span::OFFSET_WEIGHT, run.weight.into()),
            (Span::OFFSET_FAMILY, run.face.family.into()),
            (Span::OFFSET_SLANT, run.face.slant.into()),
            (Span::OFFSET_NUMERIC, run.face.numeric.into()),
            (Span::OFFSET_DECORATION, run.decorations.into()),
        ] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        wire.extend_from_slice(&bytes);
        text.push_str(&shown);
    }
    if !wire.is_empty() {
        crate::publication::insert(
            sides,
            exact_scene::MarkdownRuns::new(node),
            exact_scene::exgl::encode_base64(&wire),
        );
    }
    Ok(text)
}
