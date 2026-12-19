//! Local head entries use the same asset checks, fingerprints and cache as images.
use super::{hashed_path, Collected};
use serde_json::Value;
use sha2::{Digest, Sha256};

enum Tag {
    Script,
    Style,
    Icon(usize),
}

#[derive(Default)]
pub(super) struct Head {
    entries: Vec<(String, Tag)>,
    install: Value,
}

impl Head {
    pub(super) fn read(manifest: Option<&Value>) -> Result<Self, String> {
        let mut head = Self::default();
        let Some(m) = manifest else { return Ok(head) };
        let rows: &[Value] = match m.pointer("/host/web/head") {
            None => &[],
            Some(Value::Array(rows)) => rows,
            Some(_) => return Err("host.web.head needs an array".into()),
        };
        for row in rows {
            if let Some(script) = row.get("script") {
                if script["defer"] != true || script.as_object().is_none_or(|s| s.len() != 2) {
                    return Err("host.web.head script needs src and defer=true".into());
                }
                head.add(&script["src"], &[".js"], Tag::Script)?;
            } else if let Some(link) = row.get("link") {
                if link["rel"] != "stylesheet" || link.as_object().is_none_or(|s| s.len() != 2) {
                    return Err("host.web.head link needs href and rel=stylesheet".into());
                }
                head.add(&link["href"], &[".css"], Tag::Style)?;
            } else {
                return Err("host.web.head supports stylesheet links and deferred scripts".into());
            }
            if row.as_object().is_none_or(|r| r.len() != 1) {
                return Err("host.web.head needs one tag per entry".into());
            }
        }
        let Some(icons) = m["icons"].as_array().filter(|a| !a.is_empty()) else {
            return Ok(head);
        };
        let mut public = serde_json::Map::new();
        for key in [
            "id",
            "name",
            "short_name",
            "display",
            "start_url",
            "theme_color",
            "background_color",
        ] {
            if let Some(value) = m[key].as_str() {
                if key == "start_url"
                    && (!value.starts_with('/')
                        || value.starts_with("//")
                        || value.contains('\\')
                        || value.chars().any(char::is_control))
                {
                    return Err("start_url needs a same-origin path".into());
                }
                public.insert(key.into(), value.into());
            }
        }
        if let Some(mode) = m
            .pointer("/launch_handler/client_mode")
            .and_then(Value::as_str)
        {
            public.insert(
                "launch_handler".into(),
                serde_json::json!({"client_mode":mode}),
            );
        }
        let mut projected = Vec::new();
        for (i, icon) in icons.iter().enumerate() {
            head.add(
                &icon["src"],
                &[".png", ".svg", ".ico", ".webp"],
                Tag::Icon(i),
            )?;
            let mut item = serde_json::Map::new();
            for key in ["sizes", "type", "purpose"] {
                if let Some(value) = icon[key].as_str() {
                    item.insert(key.into(), value.into());
                }
            }
            projected.push(Value::Object(item));
        }
        public.insert("icons".into(), projected.into());
        head.install = Value::Object(public);
        Ok(head)
    }

    fn add(&mut self, value: &Value, suffixes: &[&str], tag: Tag) -> Result<(), String> {
        let path = value.as_str().unwrap_or_default();
        let path = path.strip_prefix('/').unwrap_or(path);
        if !path.starts_with("assets/")
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            || !suffixes.iter().any(|suffix| path.ends_with(suffix))
        {
            return Err(format!(
                "Web head asset {path:?} needs a local assets/ path of type {}",
                suffixes.join(", ")
            ));
        }
        self.entries.push((path.into(), tag));
        Ok(())
    }

    pub(super) fn sources(&self) -> Vec<String> {
        self.entries.iter().map(|(path, _)| path.clone()).collect()
    }

    pub(super) fn emit(mut self, into: &mut Collected) {
        for (path, tag) in self.entries {
            let url = format!("/{}", into.fingerprints[&path].published_path);
            match tag {
                Tag::Script => into
                    .head
                    .push_str(&format!(r#"<script defer src="{url}"></script>"#)),
                Tag::Style => into
                    .head
                    .push_str(&format!(r#"<link rel="stylesheet" href="{url}">"#)),
                Tag::Icon(i) => {
                    if i == 0 {
                        into.head
                            .push_str(&format!(r#"<link rel="icon" href="{url}">"#));
                    }
                    self.install["icons"][i]["src"] = url.into();
                }
            }
        }
        if self.install["start_url"].is_string() {
            let bytes = self.install.to_string().into_bytes();
            let path = hashed_path(
                "assets/app.webmanifest",
                &format!("{:x}", Sha256::digest(&bytes)),
            );
            into.head
                .push_str(&format!(r#"<link rel="manifest" href="/{path}">"#));
            into.files.insert(path, bytes);
        }
    }
}
