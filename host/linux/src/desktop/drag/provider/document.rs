//! Keep declared card pictures inside the HTML representation.
use super::{decode, Photos};
use gtk4::glib;
use scraper::{Html, Node};
use std::{collections::BTreeSet, sync::Arc};

struct Picture {
    mime: &'static str,
    bytes: Arc<[u8]>,
}

pub(super) struct Document {
    markup: String,
    marker: String,
    pictures: Vec<Picture>,
}

impl Document {
    pub fn read(html: &str, paths: Option<&str>, photos: &Photos) -> Option<Self> {
        if html.is_empty() || html.len() > 1024 * 1024 {
            return None;
        }
        let Some(paths) = paths else {
            return Some(Self {
                markup: html.into(),
                marker: String::new(),
                pictures: Vec::new(),
            });
        };
        let selected: BTreeSet<_> = decode(paths)?.into_iter().collect();
        let mut doc = Html::parse_fragment(html);
        // Choose a placeholder absent even after HTML character references
        // have been decoded. Keep binary expansion off the display thread.
        let marker = glib::uuid_string_random().to_string();
        let nodes: Vec<_> = doc
            .root_element()
            .descendants()
            .filter(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|e| matches!(e.name(), "img" | "source"))
            })
            .map(|n| n.id())
            .collect();
        let mut pictures = Vec::new();
        let mut remaining = 64 * 1024 * 1024;
        for id in nodes {
            let mut node = doc.tree.get_mut(id)?;
            let Node::Element(element) = node.value() else {
                continue;
            };
            let picture = element
                .attr("src")
                .filter(|s| element.name() == "img" && selected.contains(*s))
                .and_then(|src| {
                    Some(Picture {
                        mime: exact_linux_api::photos::mime(src)?,
                        bytes: photos.get(src)?,
                    })
                })
                .filter(|p| p.bytes.len() <= remaining);
            let Some(picture) = picture else {
                node.detach();
                continue;
            };
            remaining -= picture.bytes.len();
            element
                .attrs
                .retain(|(name, _)| !matches!(name.local.as_str(), "srcset" | "sizes"));
            let (_, src) = element
                .attrs
                .iter_mut()
                .find(|(name, _)| name.local.as_str() == "src")?;
            *src = marker.as_str().into();
            pictures.push(picture);
        }
        if pictures.is_empty() && doc.root_element().text().all(|s| s.trim().is_empty()) {
            return None;
        }
        let markup = doc.root_element().inner_html();
        if markup.matches(&marker).count() != pictures.len() {
            return None;
        }
        Some(Self {
            markup,
            marker,
            pictures,
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        if self.pictures.is_empty() {
            return self.markup.as_bytes().to_vec();
        }
        let mut parts = self.markup.split(&self.marker);
        let mut out = Vec::with_capacity(
            self.markup.len()
                + self
                    .pictures
                    .iter()
                    .map(|p| p.bytes.len().div_ceil(3) * 4)
                    .sum::<usize>(),
        );
        out.extend_from_slice(parts.next().unwrap().as_bytes());
        for (p, part) in self.pictures.iter().zip(parts) {
            out.extend_from_slice(b"data:");
            out.extend_from_slice(p.mime.as_bytes());
            out.extend_from_slice(b";base64,");
            out.extend_from_slice(glib::base64_encode(&p.bytes).as_bytes());
            out.extend_from_slice(part.as_bytes());
        }
        out
    }
}

#[test]
fn seeded_rich_resolves_quoted_sources_once_in_document_order() {
    let photos = super::catalogue();
    let html = r#"<b>Tea</b><picture><source srcset="other"><IMG alt="src='assets/a.png'" SRC='assets/b &amp; c.png' srcset="not-allowed"></picture><img src="assets/a.png">"#;
    let paths = "assets%2Fb%20%26%20c.png\n";
    let doc = Document::read(html, Some(paths), &photos).unwrap();
    let expected = glib::base64_encode(&photos.get("assets/b & c.png").unwrap());
    let first = String::from_utf8(doc.bytes()).unwrap();
    assert_eq!(first.as_bytes(), doc.bytes());
    assert_eq!(first.matches("data:image/png;base64,").count(), 1);
    assert!(first.contains(expected.as_str()));
    assert!(first.contains("alt="));
    assert!(!first.contains("srcset"));
    assert!(!first.contains("<source"));
    let cleared = Document::read(html, Some(""), &photos).unwrap();
    assert!(!String::from_utf8(cleared.bytes()).unwrap().contains("<img"));
    assert_eq!(
        Document::read(html, None, &photos).unwrap().bytes(),
        html.as_bytes()
    );
    assert!(Document::read("<p><img src='assets/gone.png'></p>", Some(paths), &photos).is_none());
}
