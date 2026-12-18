//! Authored reads of mounted test targets (LLP 1172.025.000).
use super::*;

impl<E: Carries + crate::Resolved + crate::Provenance> State<E> {
    /// Resolve once after queued turns commit, within the request that reads the node.
    pub(super) fn test_node(&mut self, target: &str) -> Result<u32, String> {
        let found = self.engine.sync(Question::Find {
            test_id: target.into(),
        });
        self.absorb(None);
        match found {
            Ok(Answered::Node(Some(node))) => Ok(node),
            Ok(Answered::Node(None)) => Err(format!("no node has test ID {target:?}")),
            _ => Err(format!("could not resolve test ID {target:?}")),
        }
    }

    pub(super) fn test_focus(&mut self, target: &str) -> Result<bool, String> {
        self.require_test()?;
        let node = self.test_node(target)?;
        Ok(self.engine.test_focus()? == Some(node))
    }

    pub(super) fn read_test_value(&self, path: &str) -> Result<api::TestValue, String> {
        match self.observe_test_value(path)? {
            api::TestValue::Unavailable(why) => Err(why),
            value => Ok(value),
        }
    }

    pub(crate) fn observe_test_value(&self, path: &str) -> Result<api::TestValue, String> {
        self.require_test()?;
        self.engine.test_value(path)
    }

    pub(super) fn test_state_holds(
        &self,
        path: &str,
        expected: &api::TestValue,
    ) -> Result<String, String> {
        let actual = self.read_test_value(path)?;
        let seen = crate::test_value::describe(&actual);
        if actual == *expected {
            Ok(seen)
        } else {
            Err(seen)
        }
    }

    pub(super) fn require_test(&self) -> Result<(), String> {
        self.test_work
            .as_ref()
            .map(|_| ())
            .ok_or_else(|| "reading test values requires an authored test session".into())
    }

    // File providers need every advertised item. The session can check the bundle
    // and export names without loading image data or building a platform provider.
    pub(super) fn drag_formats(
        &mut self,
        target: &str,
    ) -> Result<Vec<crate::api::DragFormat>, String> {
        use crate::api::DragFormat;
        use exact_core_engine::Offered;
        self.require_test()?;
        let node = self.test_node(target)?;
        self.engine
            .drag_offer(node)?
            .into_iter()
            .map(|entry| match entry {
                Offered::Value(k, v) => Ok(DragFormat::Value(k, v)),
                Offered::File(path, name) => {
                    let path = exact_location::decode_url(&path, false);
                    let name = exact_location::decode_url(&name, false);
                    let root = self.app.as_deref().ok_or("drag files need an app bundle")?;
                    let (mime, name) = export(root, &path, &name).ok_or_else(|| {
                        format!("invalid bundled drag file {path:?} named {name:?}")
                    })?;
                    Ok(DragFormat::File(mime.into(), name))
                }
            })
            .collect()
    }
}

fn export(root: &std::path::Path, path: &str, name: &str) -> Option<(&'static str, String)> {
    let relative = path.strip_prefix("assets/")?;
    if relative.contains(['\\', '\0'])
        || relative.split('/').any(|s| matches!(s, "" | "." | ".."))
        || name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', ':', '\\'])
        || name.chars().any(char::is_control)
    {
        return None;
    }
    let assets = root.canonicalize().ok()?.join("assets");
    let file = assets.join(relative).canonicalize().ok()?;
    if !file.starts_with(&assets) {
        return None;
    }
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let ext = std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        _ => return None,
    };
    let suffix = std::path::Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let named =
        if suffix == ext || (mime == "image/jpeg" && matches!(suffix.as_str(), "jpg" | "jpeg")) {
            name.to_owned()
        } else {
            format!("{name}.{ext}")
        };
    (named.len() <= 255).then_some((mime, named))
}
