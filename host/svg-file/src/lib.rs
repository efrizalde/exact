//! An SVG file as an image (LLP 1011.001): parsed from XML/CSS into typed
//! SVG operations (`SvgOp`) and natural size metadata. A browser's `<img>` of
//! an SVG is the model: no scripts, no external references, no interaction;
//! animation is ignored (§3's declared deviation).

mod css;
mod lower;
mod values;
pub mod xml;

pub use lower::{MAX_DEPTH, MAX_ELEMENTS};

use exact_kernel_style::{NodeType, PropId, PropValue, StyleProps};
use std::fmt;

/// Why a file is not an SVG this host reads, with the line it was found on.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub line: usize,
    pub message: String,
}

impl Error {
    fn at(line: usize, message: impl Into<String>) -> Self {
        Error {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

/// The browser's default size for an SVG with neither a size nor a
/// `viewBox` (CSS Images 3 §4.1's default object size, 300×150).
pub const DEFAULT_SIZE: (f32, f32) = (300.0, 150.0);

/// What the root element says of the picture's size (LLP 1011.001 D1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Natural {
    /// An absolute `width`, in CSS pixels; a percentage counts as absent.
    pub width: Option<f32>,
    /// An absolute `height`, likewise.
    pub height: Option<f32>,
    /// The `viewBox`: x, y, width, height, when it has an area.
    pub view_box: Option<[f32; 4]>,
}

impl Natural {
    /// From a root `svg`'s attributes.
    pub fn read(attrs: &[(String, String)]) -> Natural {
        let get = |name: &str| {
            attrs
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        let view_box = get("viewBox").and_then(|v| {
            let n: Vec<f32> = v
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .filter_map(|s| exact_num::parse_f64(s).ok())
                .map(|f| f as f32)
                .collect();
            (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0 && n.iter().all(|f| f.is_finite()))
                .then(|| [n[0], n[1], n[2], n[3]])
        });
        Natural {
            width: get("width").and_then(absolute_length),
            height: get("height").and_then(absolute_length),
            view_box,
        }
    }

    /// The natural size the kernel's seam carries (D1): the absolute size;
    /// one absolute dimension with the other from the `viewBox`'s ratio;
    /// the `viewBox`'s own size when the file gives no size (the declared
    /// deviation: a browser gives such an image its container's width);
    /// else the browser's default.
    pub fn size(&self) -> (f32, f32) {
        let ratio = self.view_box.map(|v| v[2] / v[3]);
        match (self.width, self.height, ratio) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some(r)) => (w, w / r),
            (None, Some(h), Some(r)) => (h * r, h),
            (None, None, Some(_)) => {
                let v = self.view_box.unwrap_or([0.0; 4]);
                (v[2], v[3])
            }
            (Some(w), None, None) => (w, DEFAULT_SIZE.1),
            (None, Some(h), None) => (DEFAULT_SIZE.0, h),
            (None, None, None) => DEFAULT_SIZE,
        }
    }
}

/// A length with an absolute unit in CSS pixels; `None` for a percentage
/// or a unit no picture resolves. `em` and `rem` are the initial 16 px.
fn absolute_length(text: &str) -> Option<f32> {
    length_pixels(text, true).filter(|n| *n > 0.0)
}

fn length_pixels(text: &str, initial_font: bool) -> Option<f32> {
    let text = text.trim();
    // The longest prefix that is a number: `2em` is 2 and `em`, not `2e` and `m`.
    let split = (1..=text.len())
        .rev()
        .find(|&i| text.is_char_boundary(i) && exact_num::parse_f64(&text[..i]).is_ok())?;
    let (number, unit) = text.split_at(split);
    let n = exact_num::parse_f64(number).ok()? as f32;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let per = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        "q" => 96.0 / 101.6,
        "em" | "rem" if initial_font => 16.0,
        _ => return None,
    };
    let pixels = n * per;
    pixels.is_finite().then_some(pixels)
}

/// A minimal lowered SVG tree operation produced by [`parse`].
#[derive(Debug, Clone)]
pub enum SvgOp {
    /// Allocate a node with the given SVG or container [`NodeType`].
    CreateView { id: u32, node_type: NodeType },
    /// Set a typed prop on `id`.
    SetProp {
        id: u32,
        prop: PropId,
        value: PropValue,
    },
    /// Apply a style patch to `id`.
    SetStyle { id: u32, patch: Box<StyleProps> },
    /// Set the ordered children of `id`.
    SetChildren { id: u32, children: Vec<u32> },
    /// Attach `id` as the document root.
    AttachRoot { id: u32 },
}

/// A parsed document: the ops that describe it under a root view holding the `svg`.
#[derive(Debug, Clone)]
pub struct Document {
    pub ops: Vec<SvgOp>,
    /// The root view's id (`SvgOp::AttachRoot`).
    pub root: u32,
    /// The `svg` node's id.
    pub svg: u32,
    pub natural: Natural,
    /// What was dropped or not read, each named once, for the build check
    /// and the host's log.
    pub warnings: Vec<String>,
    /// Whether the picture has text, which a host draws where its fonts
    /// are (D3).
    pub text: bool,
    /// Image-local font stacks, indexed from 8 after the built-in generics.
    /// Each member is `(installed_family, name)`; false names a generic.
    pub fonts: Vec<Vec<(bool, String)>>,
}

/// Whether `bytes` begin an SVG document: optional BOM, white space,
/// comments, an XML declaration and a DOCTYPE before `<svg`, as a browser
/// sniffs one (the file name decides nothing).
pub fn sniff(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(4096)]) else {
        // A prefix cut inside a multibyte sequence: read what is whole.
        let valid = std::str::from_utf8(bytes)
            .map(|s| s.len())
            .unwrap_or_else(|e| e.valid_up_to());
        return std::str::from_utf8(&bytes[..valid]).is_ok_and(sniff_text);
    };
    sniff_text(text)
}

fn sniff_text(text: &str) -> bool {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        if rest.starts_with("<svg:svg") {
            return true;
        }
        if let Some(after) = rest.strip_prefix("<svg") {
            return after.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/');
        }
        if let Some(after) = rest.strip_prefix("<!--") {
            match after.find("-->") {
                Some(i) => rest = after[i + 3..].trim_start(),
                None => return false,
            }
        } else if rest.starts_with("<?")
            || rest.starts_with("<!DOCTYPE")
            || rest.starts_with("<!doctype")
        {
            match rest.find('>') {
                Some(i) => rest = rest[i + 1..].trim_start(),
                None => return false,
            }
        } else {
            return false;
        }
    }
}

/// The natural size a header read gives from a prefix of the file (D4):
/// the root tag's attributes alone. `None` when the prefix holds no root
/// tag or the document is not SVG.
pub fn natural(prefix: &[u8]) -> Option<Natural> {
    if !sniff(prefix) {
        return None;
    }
    let valid = std::str::from_utf8(prefix)
        .map(|s| s.len())
        .unwrap_or_else(|e| e.valid_up_to());
    let text = std::str::from_utf8(&prefix[..valid]).ok()?;
    let (name, attrs) = xml::root_tag(text)?;
    (name == "svg" || name == "svg:svg").then(|| Natural::read(&attrs))
}

/// Parse a document into its ops. With no user languages supplied to this
/// loader, elements supporting `systemLanguage` fail its condition when present.
pub fn parse(text: &str) -> Result<Document, Error> {
    parse_with_styles(text, |_, _, _| {})
}

/// Observe cascaded style literals for hosts compiling static vector records.
pub fn parse_with_styles(
    text: &str,
    mut observe: impl FnMut(u32, exact_kernel_style::StyleId, &exact_kernel_style::StyleValue<'_>),
) -> Result<Document, Error> {
    lower::lower(xml::tokenize(text)?.events, &mut observe)
}

impl Document {
    /// Whether the picture contains an SVG island (`<mask>`, `<filter>`, or a
    /// non-`none` `filter` style on an SVG element).
    pub fn islands(&self) -> bool {
        let mut svg_ids = std::collections::HashSet::new();
        for op in &self.ops {
            if let SvgOp::CreateView { id, node_type } = op {
                if matches!(node_type, NodeType::SvgMask | NodeType::SvgFilter) {
                    return true;
                }
                if *node_type == NodeType::Svg || node_type.is_svg_element() {
                    svg_ids.insert(*id);
                }
            }
        }
        self.ops.iter().any(|op| {
            matches!(
                op,
                SvgOp::SetStyle { id, patch }
                    if svg_ids.contains(id) && !patch.filter.is_none()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_style(doc: &Document, id: u32) -> StyleProps {
        let mut style = StyleProps::default();
        for op in &doc.ops {
            if let SvgOp::SetStyle { id: target, patch } = op {
                if *target == id {
                    style.apply_patch(patch);
                }
            }
        }
        style
    }

    fn created_types(doc: &Document) -> Vec<(u32, NodeType)> {
        doc.ops
            .iter()
            .filter_map(|op| match op {
                SvgOp::CreateView { id, node_type } => Some((*id, *node_type)),
                _ => None,
            })
            .collect()
    }

    /// Warning truncation must not split a multibyte character.
    #[test]
    fn a_long_refused_value_with_wide_characters_loads() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20"><text x="0" y="15" font-style="'游ゴシック体', YuGothic, '游ゴシック Medium', 'Yu Gothic Medium', sans-serif">こんにちは</text></svg>"#;
        assert!(parse(svg).is_ok());
    }

    #[test]
    fn the_natural_size_follows_the_browser_with_the_viewbox_deviation() {
        let n = |attrs: &[(&str, &str)]| {
            Natural::read(
                &attrs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(n(&[("width", "24"), ("height", "12")]).size(), (24.0, 12.0));
        assert_eq!(
            n(&[("width", "1in"), ("height", "0.5in")]).size(),
            (96.0, 48.0)
        );
        assert_eq!(
            n(&[("width", "100"), ("viewBox", "0 0 4 2")]).size(),
            (100.0, 50.0)
        );
        assert_eq!(
            n(&[("height", "2em"), ("viewBox", "0,0,4,2")]).size(),
            (64.0, 32.0)
        );
        assert_eq!(
            n(&[("viewBox", "10 10 400 300")]).size(),
            (400.0, 300.0),
            "the declared deviation: the viewBox as the size"
        );
        assert_eq!(
            n(&[
                ("width", "100%"),
                ("height", "100%"),
                ("viewBox", "0 0 4 2")
            ])
            .size(),
            (4.0, 2.0),
            "percentages count as absent"
        );
        assert_eq!(n(&[]).size(), DEFAULT_SIZE);
        assert_eq!(n(&[("width", "40")]).size(), (40.0, 150.0));
        assert_eq!(
            n(&[("viewBox", "0 0 0 2")]).view_box,
            None,
            "no area is no viewBox"
        );
    }

    #[test]
    fn sniffing_reads_the_bytes_not_the_name() {
        assert!(sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"));
        assert!(sniff(
            "\u{feff}  <?xml version=\"1.0\"?>\n<!-- made by hand -->\n<!DOCTYPE svg>\n<svg/>"
                .as_bytes()
        ));
        assert!(sniff(b"<svg:svg xmlns:svg=\"x\">"));
        assert!(!sniff(b"\x89PNG\r\n"));
        assert!(!sniff(b"<svgfoo>"));
        assert!(!sniff(b"<html><svg/></html>"));
        assert!(
            sniff("<svg width=\"1\">\u{e9}".as_bytes()[..16].as_ref()),
            "a prefix cut inside a character"
        );
    }

    #[test]
    fn the_header_gives_the_natural_size_from_a_prefix() {
        let n = natural(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"320\" height=\"80\" viewBox=\"0 0 32 8\"><path d=\"M0 0").unwrap();
        assert_eq!(
            (n.size(), n.view_box),
            ((320.0, 80.0), Some([0.0, 0.0, 32.0, 8.0]))
        );
        assert!(natural(b"<svg").is_none(), "no complete root tag yet");
        assert!(natural(b"<?xml version=\"1.0\"?><!-- ...").is_none());
    }

    #[test]
    fn a_wordmark_parses_to_its_svg_nodes_and_natural_size() {
        let doc = parse("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 10\">\n  <rect x=\"0\" y=\"0\" width=\"10\" height=\"10\" fill=\"#f00\"/>\n  <circle cx=\"15\" cy=\"5\" r=\"4\" fill=\"#00f\" stroke=\"#000\" stroke-width=\"0.5\"/>\n</svg>").unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(doc.natural.size(), (20.0, 10.0));
        let types: Vec<NodeType> = created_types(&doc).into_iter().map(|(_, t)| t).collect();
        assert!(types.contains(&NodeType::Svg));
        assert!(types.contains(&NodeType::SvgRect));
        assert!(types.contains(&NodeType::SvgCircle));
    }

    #[test]
    fn what_a_browser_drops_from_a_picture_is_dropped_with_a_warning() {
        let text = "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" width=\"10\" height=\"10\" inkscape:version=\"1.0\">\n<title>Mark</title>\n<style>.a{fill:#0f0}</style>\n<script>alert(1)</script>\n<defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#fff\"/></linearGradient></defs>\n<a href=\"https://example.com\"><rect class=\"a\" width=\"5\" height=\"5\"><animate attributeName=\"width\" to=\"10\" dur=\"1s\"/></rect></a>\n<image xlink:href=\"https://example.com/x.png\" width=\"1\" height=\"1\"/>\n<use xlink:href=\"#g\"/>\n<switch><g requiredExtensions=\"x\"><circle r=\"1\"/></g><g><rect width=\"1\" height=\"1\"/></g><g><rect width=\"9\" height=\"9\"/></g></switch>\n<inkscape:grid/>\n</svg>";
        let doc = parse(text).unwrap();
        let w = doc.warnings.join("\n");
        assert!(w.contains("`<script>` does not run"), "{w}");
        assert!(w.contains("animation inside an image is ignored"), "{w}");
        assert!(w.contains("`<image>` is dropped from an SVG image"), "{w}");
        assert!(
            !w.contains("inkscape"),
            "a foreign element is ignored without a word: {w}"
        );
    }

    #[test]
    fn foreign_elements_with_combining_marks_are_ignored() {
        let doc = parse("<svg xmlns:m='urn:m'><m:cafe\u{301}></m:cafe\u{301}><rect width='5' height='5'/></svg>").unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let rects = created_types(&doc)
            .into_iter()
            .filter(|(_, t)| *t == NodeType::SvgRect)
            .count();
        assert_eq!(rects, 1);
    }

    #[test]
    fn external_hrefs_warn_and_leave_link_contents_and_local_references() {
        for attr in ["href", "xlink:href"] {
            let text = format!(
                "<svg xmlns:xlink='http://www.w3.org/1999/xlink'><defs><rect id='r' width='5' height='5'/></defs><use {attr}='#r'/><use {attr}='https://example.com/x.svg#r'/><a {attr}='https://example.com'><rect width='2' height='2'/></a></svg>"
            );
            let doc = parse(&text).unwrap();
            let warnings = &doc.warnings;
            assert_eq!(warnings.len(), 2, "{warnings:?}");
            for (warning, tag) in warnings.iter().zip(["use", "a"]) {
                assert!(warning.contains(&format!("on `<{tag}>`")), "{warning}");
                assert!(warning.contains("external reference"), "{warning}");
            }
        }
    }

    #[test]
    fn a_stylesheet_and_a_style_attribute_cascade_over_presentation_attributes() {
        let doc = parse("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><style>rect{fill:#0f0} .x{fill:#00f}</style><rect id=\"r\" class=\"x\" width=\"1\" height=\"1\" fill=\"#f00\" style=\"stroke:#123456\"/></svg>").unwrap();
        let style = node_style(&doc, doc.svg + 1);
        let fill = format!("{:?}", style.fill);
        // 0x0000ffff: blue, the class's, over the attribute's red and the type rule's green.
        assert!(
            fill.contains("65535"),
            "the class wins over the attribute: {fill}"
        );
    }

    #[test]
    fn bounds_and_malformed_files_are_the_named_error() {
        assert!(parse("<svg><g>")
            .unwrap_err()
            .to_string()
            .contains("never closed"));
        assert!(parse("<html/>")
            .unwrap_err()
            .message
            .contains("not `<svg>`"));
        let mut deep = String::from("<svg>");
        for _ in 0..=MAX_DEPTH {
            deep.push_str("<g>");
        }
        for _ in 0..=MAX_DEPTH {
            deep.push_str("</g>");
        }
        deep.push_str("</svg>");
        assert!(parse(&deep).unwrap_err().message.contains("nested deeper"));
    }

    #[test]
    fn a_picture_shows_an_island_for_a_mask_or_a_filter() {
        let islands = |body: &str| {
            parse(&format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\">{body}</svg>"
            ))
            .unwrap()
            .islands()
        };
        assert!(islands(
            "<mask id=\"m\" style=\"mask-type:luminance\"><path d=\"M0 0H10V10H0Z\" fill=\"white\"/></mask>\
             <g mask=\"url(#m)\"><path d=\"M0 0H5V5H0Z\" fill=\"red\"/></g>"
        ));
        assert!(islands(
            "<filter id=\"f\"><feGaussianBlur stdDeviation=\"1\"/></filter><rect width=\"5\" height=\"5\" filter=\"url(#f)\"/>"
        ));
        assert!(islands(
            "<rect width=\"5\" height=\"5\" style=\"filter: blur(1px)\"/>"
        ));
        assert!(!islands(
            "<clipPath id=\"c\"><rect width=\"5\" height=\"5\"/></clipPath>\
             <g clip-path=\"url(#c)\"><path d=\"M0 0H10V10H0Z\" fill=\"red\"/></g>"
        ));
        assert!(!islands(
            "<rect width=\"5\" height=\"5\" style=\"filter: none\"/>"
        ));
    }

    #[test]
    fn oversized_and_amplifying_stylesheets_are_refused_within_bounds() {
        let selectors = vec!["a"; 25_000].join(",");
        let decls = "f:1;".repeat(12_500);
        let fanout = format!("<svg><style>{selectors}{{{decls}}}</style><rect/></svg>");
        assert!(parse(&fanout).err().unwrap().message.contains("rules"));

        let many_rules = format!("<svg><style>{}</style></svg>", "a{}".repeat(349_000));
        assert!(parse(&many_rules).err().unwrap().message.contains("rules"));

        let many_matching = format!(
            "<svg><style>{}{{{}}}</style>{}</svg>",
            vec!["rect"; 2_000].join(","),
            "fill:red;".repeat(600),
            "<rect width=\"1\" height=\"1\"/>".repeat(2),
        );
        assert!(parse(&many_matching)
            .err()
            .unwrap()
            .message
            .contains("matching"));

        let inline_many = format!(
            "<svg><rect width=\"1\" height=\"1\" style=\"{}fill:#0f0\"/></svg>",
            "fill:#f00;".repeat(5_000)
        );
        assert!(parse(&inline_many).is_ok());

        // A second `<style>` element overrides an equal-specificity rule from the first.
        let cascade = parse(
            "<svg viewBox=\"0 0 1 1\"><style>rect{fill:#f00}</style><style>rect{fill:#00f}</style><rect width=\"1\" height=\"1\"/></svg>",
        )
        .unwrap();
        let style = node_style(&cascade, cascade.svg + 1);
        assert!(format!("{:?}", style.fill).contains("65535"));
    }

    /// A rule repeating a long value matched by many elements copies each
    /// element's winning value once, and values past the applied-bytes cap
    /// are refused by name; many `style=""` attributes with no `<style>`
    /// element charge no stylesheet budget.
    #[test]
    fn repeated_long_values_and_many_inline_styles_stay_within_their_bounds() {
        let value = "#0f0".repeat(512);
        let repeated = format!(
            "<svg viewBox=\"0 0 1 1\"><style>rect{{{}}}</style>{}</svg>",
            format!("fill:{value};").repeat(400),
            "<rect width=\"1\" height=\"1\"/>".repeat(400),
        );
        assert!(parse(&repeated).is_ok());
        // A property this host does not draw: it is copied, then warned about.
        let huge = format!(
            "<svg viewBox=\"0 0 1 1\"><style>rect{{x-unknown:{}}}</style>{}</svg>",
            "a".repeat(900 * 1024),
            "<rect width=\"1\" height=\"1\"/>".repeat(80),
        );
        assert!(parse(&huge)
            .err()
            .unwrap()
            .message
            .contains("applied to elements exceed"));
        let inline = format!(
            "<svg viewBox=\"0 0 1 1\">{}</svg>",
            format!(
                "<rect width=\"1\" height=\"1\" style=\"fill:#0f0{}\"/>",
                ";".repeat(60)
            )
            .repeat(20_000),
        );
        assert!(parse(&inline).is_ok());
    }
}
