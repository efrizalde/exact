//! Capability checks shared by the Linux builder and the installed presenter.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxAccess {
    Plain,
    ClipboardWrite,
    Camera,
}

pub fn linux_access(schema: &ModuleSchema) -> Result<LinuxAccess, String> {
    let id = &schema.package_id;
    let [slice] = schema.slices.as_slice() else {
        return Err(format!("{id} requires a single local slice"));
    };
    let access = match slice.grants.as_slice() {
        [] => return Ok(LinuxAccess::Plain),
        [GrantSpec::Capability { name }] if name == "clipboard.write" => {
            LinuxAccess::ClipboardWrite
        }
        [GrantSpec::Capability { name }] if name == "media.camera" => LinuxAccess::Camera,
        other => return Err(format!("{id} requires unsupported Linux grants {other:?}")),
    };
    if access == LinuxAccess::Camera && schema.views.is_empty() {
        return Err(format!("{id} needs a view to receive camera frames"));
    }
    if schema.operations.is_empty()
        || !schema.operations.iter().all(|op| {
            op.affinity == ExecutionAffinity::Main
                && op.requires_foreground
                && op.requires_user_activation
                && (op.result == TypeRef::Bool
                    || (access == LinuxAccess::Camera
                        && matches!(op.result, TypeRef::String { .. })))
        })
    {
        return Err(format!(
            "{id} needs a foreground presentation with a supported result"
        ));
    }
    Ok(access)
}

impl Release {
    /// A union of grants cannot detect two packages exchanging requirements.
    pub fn linux_capabilities(
        &self,
        schemas: &[&ModuleSchema],
    ) -> Result<BTreeSet<String>, String> {
        if self.target != Target::Linux
            || !self.protocol_routes.is_empty()
            || self
                .surface
                .entries
                .iter()
                .any(|e| !self.implementations.contains_key(&e.package_id))
            || !self
                .implementations
                .keys()
                .eq(schemas.iter().map(|s| &s.package_id))
        {
            return Err("Linux module registry and release disagree".into());
        }
        let mut grants = BTreeSet::new();
        for schema in schemas {
            linux_access(schema)?;
            let digest =
                crate::digest::target_schema_digest(schema, "default", "core", self.target)?;
            let mut exports = self
                .surface
                .entries
                .iter()
                .filter(|e| e.package_id == schema.package_id)
                .peekable();
            if exports.peek().is_none() || exports.any(|e| e.target_schema_digest != digest) {
                return Err(format!(
                    "Linux package schema changed for {}",
                    schema.package_id
                ));
            }
            grants.extend(schema.slices[0].grants.iter().cloned());
        }
        if grants != self.grants {
            return Err("Linux module permissions and release disagree".into());
        }
        grants
            .into_iter()
            .map(|grant| match grant {
                GrantSpec::Capability { name } => Ok(name),
                _ => Err("unsupported Linux grant scope".into()),
            })
            .collect()
    }
}
