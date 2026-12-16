//! Per-window Pango shaping for the Linux game trial (LLP 1244 D1).
#![forbid(unsafe_code)]

use exact_game_host::OsTextBridge;

use exact_game_os_text::decode::{
    encode_rasterized_glyph, encode_shaped_line, DecodedShapedGlyph, DecodedShapedLine,
    GLYPH_FLAG_COLOR, MAX_GLYPH_DIM, MAX_LINE_GLYPHS,
};
use exact_game_os_text::fallback;
use exact_gpu_painter::{GlyphBitmap, GlyphFormat};
use pangocairo::{
    cairo,
    pango::{self, prelude::*},
};
use std::{collections::HashMap, sync::Mutex};

const SCALE: f32 = pango::SCALE as f32;
// If shaping refuses a line, OsGlyphEngine returns the two fallback faces.
const FIRST_FACE: u32 = fallback::FALLBACK_COLOR_FACE + 1;
const MAX_GLYPHS: usize = exact_game_os_text::MAX_MEMO_GLYPHS;
const MAX_BYTES: usize = 2 * 1024 * 1024;

// Pango objects stay on the thread that shapes the line. Only immutable
// packets and descriptions survive the call. The atlas may still hold any
// issued index, so a session never reassigns one.
#[derive(Default)]
pub(super) struct Text(Mutex<Fonts>);

#[derive(Default)]
struct Fonts {
    faces: Vec<(pango::FontDescription, u32)>,
    keys: HashMap<(u32, u32), u16>,
    glyphs: Vec<Glyph>,
    bytes: usize,
}

struct Glyph {
    face: u32,
    flags: u16,
    packet: Vec<u8>,
}

impl Fonts {
    fn face(&mut self, font: &pango::Font, size: f32) -> Option<u32> {
        let key = (font.describe_with_absolute_size(), size.to_bits());
        if let Some(i) = self.faces.iter().position(|v| v == &key) {
            return Some(i as u32);
        }
        if self.faces.len() >= 64 {
            return None;
        }
        let id = self.faces.len() as u32;
        self.faces.push(key);
        Some(id)
    }

    fn intern(&mut self, font: &pango::Font, face: u32, info: &pango::GlyphInfo) -> Option<u16> {
        let key = (face, info.glyph());
        if let Some(id) = self.keys.get(&key) {
            return Some(*id);
        }
        if self.glyphs.len() >= MAX_GLYPHS {
            return None;
        }
        let glyph = render(font, face, info)?;
        if self.bytes + glyph.packet.len() > MAX_BYTES {
            return None;
        }
        let id = self.glyphs.len() as u16;
        self.bytes += glyph.packet.len();
        self.glyphs.push(glyph);
        self.keys.insert(key, id);
        Some(id)
    }
}

fn layout(text: &str, size: f32, bold: bool) -> Option<pango::Layout> {
    let context = pangocairo::FontMap::default().create_context();
    // A mask can be drawn over any background. LCD coverage depends on
    // subpixel order and would also look like a coloured glyph.
    let mut options = cairo::FontOptions::new().ok()?;
    options.set_antialias(cairo::Antialias::Gray);
    pangocairo::functions::context_set_font_options(&context, Some(&options));
    let layout = pango::Layout::new(&context);
    let mut desc = pango::FontDescription::from_string("Sans");
    desc.set_absolute_size(f64::from(size * SCALE));
    if bold {
        desc.set_weight(pango::Weight::Bold);
    }
    layout.set_font_description(Some(&desc));
    layout.set_text(text);
    Some(layout)
}

impl OsTextBridge for Text {
    fn backend_name(&self) -> &'static str {
        "Pango"
    }

    fn shape_line(&self, text: &str, size: f32, bold: bool) -> Option<Vec<u8>> {
        if text.len() > MAX_LINE_GLYPHS * 4
            || text.contains(['\n', '\r', '\0'])
            || !(1.0..=128.).contains(&size)
        {
            return None;
        }
        let layout = layout(text, size, bold)?;
        let line = layout.line_readonly(0)?;
        let (_, logical) = line.extents();
        let mut fonts = self.0.lock().ok()?;
        let mut x = 0;
        let mut glyphs = Vec::new();
        for run in line.runs() {
            let font = run.item().analysis().font();
            let face = fonts.face(&font, size)?;
            for info in run.glyph_string().glyph_info() {
                if glyphs.len() >= MAX_LINE_GLYPHS {
                    return None;
                }
                let gid = fonts.intern(&font, face, info)?;
                let geometry = info.geometry();
                glyphs.push(DecodedShapedGlyph {
                    face_index: FIRST_FACE + face,
                    gid,
                    flags: fonts.glyphs[gid as usize].flags,
                    x: (x + geometry.x_offset()) as f32 / SCALE,
                    y: geometry.y_offset() as f32 / SCALE,
                    advance: geometry.width() as f32 / SCALE,
                });
                x += geometry.width();
            }
        }
        Some(encode_shaped_line(&DecodedShapedLine {
            ascent: -logical.y() as f32 / SCALE,
            descent: (logical.height() + logical.y()) as f32 / SCALE,
            leading: 0.,
            total_advance: x as f32 / SCALE,
            glyphs,
        }))
    }

    fn rasterize_glyph(&self, face: u32, gid: u16, size: f32) -> Option<Vec<u8>> {
        if face < FIRST_FACE {
            return fallback::rasterize(face, gid, size.to_bits())
                .as_ref()
                .map(encode_rasterized_glyph);
        }
        let face = face - FIRST_FACE;
        let fonts = self.0.lock().ok()?;
        let glyph = fonts.glyphs.get(gid as usize)?;
        if glyph.face != face || fonts.faces.get(face as usize)?.1 != size.to_bits() {
            return None;
        }
        Some(glyph.packet.clone())
    }
}

fn render(font: &pango::Font, face: u32, info: &pango::GlyphInfo) -> Option<Glyph> {
    let mut single = pango::GlyphString::new();
    single.set_size(1);
    let one = &mut single.glyph_info_mut()[0];
    one.clone_from(info);
    // EXSL already includes the shaping offsets.
    one.geometry_mut().set_x_offset(0);
    one.geometry_mut().set_y_offset(0);
    let (ink, _) = single.extents(font);
    let left = ink.x().div_euclid(pango::SCALE);
    let top = ink.y().div_euclid(pango::SCALE);
    let width = ((ink.x() + ink.width() + pango::SCALE - 1).div_euclid(pango::SCALE) - left).max(1);
    let height =
        ((ink.y() + ink.height() + pango::SCALE - 1).div_euclid(pango::SCALE) - top).max(1);
    if width.max(height) > MAX_GLYPH_DIM as i32 {
        return None;
    }
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        cr.move_to(f64::from(-left), f64::from(-top));
        cr.set_source_rgb(1., 1., 1.);
        pangocairo::functions::show_glyph_string(&cr, font, &mut single);
        cr.status().ok()?;
    }
    let bytes = surface.data().ok()?;
    let pixels = bytes.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(bytes.len());
    let mut color = false;
    for pixel in pixels {
        let [a, r, g, b] = u32::from_ne_bytes(*pixel).to_be_bytes();
        color |= r != g || g != b;
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    let (flags, format, pixels) = if color {
        (GLYPH_FLAG_COLOR, GlyphFormat::Rgba8, rgba)
    } else {
        (
            0,
            GlyphFormat::Alpha8,
            rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect(),
        )
    };
    let packet = encode_rasterized_glyph(&GlyphBitmap {
        width: width as u32,
        height: height as u32,
        bearing_x: left.try_into().ok()?,
        bearing_y: (-top).try_into().ok()?,
        format,
        pixels,
    });
    Some(Glyph {
        face,
        flags,
        packet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_os_text::decode::{
        decode_rasterized_glyph, decode_shaped_line, GLYPH_FLAG_COLOR,
    };
    use exact_gpu_painter::GlyphFormat;

    #[test]
    #[ignore = "requires a system sans and Noto Color Emoji"]
    fn session_text_keeps_ink_faces_and_size_separate() {
        let text = Text::default();
        let shape = |s, bold| decode_shaped_line(&text.shape_line(s, 20., bold).unwrap()).unwrap();
        let line = shape("A🔥", false);
        let [a, fire] = line.glyphs[..] else {
            panic!("expected two glyphs")
        };
        assert!(a.advance > 0. && fire.x == a.advance);
        assert_eq!(line.total_advance, a.advance + fire.advance);
        assert!(line.ascent > 0. && line.descent > 0.);
        assert_eq!(a.flags, 0);
        assert_ne!(a.face_index, fire.face_index);
        assert_eq!(fire.flags, GLYPH_FLAG_COLOR);
        assert_ne!(a.face_index, shape("A", true).glyphs[0].face_index);
        assert_eq!(line, shape("A🔥", false));
        let alpha = text.rasterize_glyph(a.face_index, a.gid, 20.).unwrap();
        let alpha = decode_rasterized_glyph(&alpha).unwrap();
        assert_eq!(alpha.format, GlyphFormat::Alpha8);
        assert!(alpha.bearing_y > 0 && alpha.pixels.contains(&255));
        let color = text
            .rasterize_glyph(fire.face_index, fire.gid, 20.)
            .unwrap();
        let color = decode_rasterized_glyph(&color).unwrap();
        assert_eq!(color.format, GlyphFormat::Rgba8);
        assert!(color
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|[r, _, b, a]| *r > 210 && *b < 80 && *a > 220));
        assert!(color
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|[r, g, b, a]| r <= a && g <= a && b <= a));
        assert!(text.rasterize_glyph(a.face_index, a.gid, 18.).is_none());
        assert!(text.rasterize_glyph(fire.face_index, a.gid, 20.).is_none());
        assert!(Text::default()
            .rasterize_glyph(a.face_index, a.gid, 20.)
            .is_none());
        assert!(text.shape_line("A", f32::NAN, false).is_none());
        assert!(text.shape_line("A\0B", 20., false).is_none());
    }

    #[test]
    fn full_session_can_still_render_the_shared_fallback() {
        use exact_game_os_text::OsGlyphEngine;
        use exact_gpu_painter::GlyphRasterizer;
        use std::sync::Arc;

        let text = Arc::new(Text::default());
        let mut engine = OsGlyphEngine::new();
        engine.set_host_bridge(text.backend_name(), text.clone());
        let line = engine.shape_line("A", 18., false, u32::MAX, 0);
        let run = &line.runs[0];
        text.0.lock().unwrap().bytes = MAX_BYTES;
        let overflow = engine.shape_line("B", 18., false, u32::MAX, 0);
        let fallback = &overflow.runs[0];
        assert_ne!(fallback.face_index, run.face_index);
        let read = |e: &mut OsGlyphEngine, r: &exact_gpu_painter::ExglRun| {
            e.rasterize(r.face_index, r.glyphs[0].gid, r.size_bits)
                .unwrap()
                .pixels
        };
        assert_ne!(read(&mut engine, run), read(&mut engine, fallback));
    }

    #[test]
    fn painted_line_matches_pango() {
        let text = Text::default();
        for (s, size, bold) in [
            ("AV  g", 15., true),
            ("A  🔥  g", 20., false),
            ("⚡  COMBO  x2", 26., true),
        ] {
            let layout = layout(s, size, bold).unwrap();
            let mut reference =
                cairo::ImageSurface::create(cairo::Format::ARgb32, 512, 96).unwrap();
            {
                let cr = cairo::Context::new(&reference).unwrap();
                cr.move_to(8., 8.);
                cr.set_source_rgb(1., 1., 1.);
                pangocairo::functions::show_layout(&cr, &layout);
            }
            let mut image = vec![0u8; 512 * 96 * 4];
            let line = decode_shaped_line(&text.shape_line(s, size, bold).unwrap()).unwrap();
            for g in &line.glyphs {
                let packet = text.rasterize_glyph(g.face_index, g.gid, size).unwrap();
                let bmp = decode_rasterized_glyph(&packet).unwrap();
                let x = (8. + g.x + f32::from(bmp.bearing_x)).floor() as usize;
                let y = (8. + line.ascent + g.y - f32::from(bmp.bearing_y)).floor() as usize;
                for i in 0..(bmp.width * bmp.height) as usize {
                    let [r, g, b, a] = match bmp.format {
                        GlyphFormat::Alpha8 => [bmp.pixels[i]; 4],
                        GlyphFormat::Rgba8 => bmp.pixels.as_chunks::<4>().0[i],
                    };
                    if a == 0 {
                        continue;
                    }
                    let row = y + i / bmp.width as usize;
                    let col = x + i % bmp.width as usize;
                    let dst = (row * 512 + col) * 4;
                    image[dst..dst + 4]
                        .copy_from_slice(&u32::from_be_bytes([a, r, g, b]).to_ne_bytes());
                }
            }
            let expected = reference.data().unwrap();
            let differences = image
                .iter()
                .zip(expected.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert!(image.iter().any(|v| *v != 0));
            assert_eq!(differences, 0, "{s}");
        }
    }
}
