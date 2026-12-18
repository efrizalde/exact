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

    pub(super) fn test_name(&mut self, target: &str) -> Result<String, String> {
        self.require_test()?;
        let node = self.test_node(target)?;
        let name = self.engine.read_engine().control_name(node)?;
        name.ok_or_else(|| format!("no accessible control has test ID {target:?}"))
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
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', ':', '\\'])
        || name.chars().any(char::is_control)
    {
        return None;
    }
    let assets = root.canonicalize().ok()?.join("assets");
    let (_, mime, _) = crate::test_driver::photo(&assets, relative)?;
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    let suffix = name
        .rsplit_once('.')
        .map_or("", |(_, suffix)| suffix)
        .to_ascii_lowercase();
    let named =
        if suffix == ext || (mime == "image/jpeg" && matches!(suffix.as_str(), "jpg" | "jpeg")) {
            name.to_owned()
        } else {
            format!("{name}.{ext}")
        };
    (named.len() <= 255).then_some((mime, named))
}
