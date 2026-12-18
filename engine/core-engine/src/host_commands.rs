use super::*;
use exact_plan::Value;

fn share(args: &[Value], origin: Option<u32>) -> Option<Box<ShareRequest<String>>> {
    let [title, text, url, files] = args else {
        return None;
    };
    let pictures = match files {
        Value::Option(None) => Vec::new(),
        Value::List(entries) if !entries.is_empty() => entries
            .iter()
            .map(|entry| {
                // Only scene references are available without a file grant.
                entry
                    .as_str()?
                    .strip_prefix('#')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    Some(Box::new(ShareRequest {
        origin,
        title: title.as_str().unwrap_or_default().to_owned(),
        text: text.as_str().unwrap_or_default().to_owned(),
        url: url.as_str().map(str::to_owned),
        pictures,
    }))
}

fn reveal<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    args: &[Value],
) -> Option<PendingHostCommand> {
    let align = |v: &Value, default| match v.as_str() {
        Some("start") => 0,
        Some("center") => 1,
        Some("end") => 2,
        Some("nearest") => 3,
        _ => default,
    };
    let options = |block: &Value, inline: &Value, behavior: &Value| RevealPosition::Align {
        block: align(block, 0),
        inline: align(inline, 3),
        smooth: behavior.as_str() == Some("smooth"),
    };
    let (target, position) = match args {
        [name, block, inline, behavior] => (
            RevealTarget::Element(name.as_str()?.to_owned()),
            options(block, inline, behavior),
        ),
        [name, key, block, inline, behavior, outer, offset] => {
            let outer = match outer {
                Value::Option(None) => None,
                value => Some(value),
            };
            let position = match offset {
                Value::Number(n) if n.is_finite() && (*n as f32).is_finite() => {
                    RevealPosition::Offset((*n as f32).to_bits())
                }
                Value::Option(None) => options(block, inline, behavior),
                _ => return None,
            };
            let row = session
                .reveal_row(
                    name.as_str()?,
                    key,
                    block.as_str().unwrap_or("start"),
                    outer,
                )
                .ok()??;
            (RevealTarget::Row(row), position)
        }
        _ => return None,
    };
    Some(PendingHostCommand::Reveal(target, position))
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Single-pass ordered host command drain gated behind
    /// `SELECT & HOST_COMMANDS != 0` so `apps/hello` pays `+0 B` (`LLP 1258.001` D3, `P9`).
    pub(super) fn collect_host_commands(&mut self, origin: Option<exact_core::SlotId>) {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let drained = session.drain_command_overloads(|name, n| {
            matches!(name, "setScheme" | "focus" | "blur")
                || (cfg!(any(exact_host_appkit, target_os = "ios")) && name == "share")
                || (Self::HOST_REVEALS && name == "scrollBy" && n == 3)
                || (cfg!(any(exact_host_appkit, target_os = "ios")) && name == "openURL" && n == 1)
                || (Self::HOST_REVEALS && name == "scrollIntoView")
                || (cfg!(exact_host_appkit)
                    && (exact_core_plan::appkit_command(name) || name == "selectText"))
        });
        let session_id = self.view.scene.session();
        for (name, args) in drained {
            let command = match (name.as_str(), args.as_slice()) {
                ("share", args) if cfg!(any(exact_host_appkit, target_os = "ios")) => {
                    let node = origin.and_then(|slot| {
                        self.view
                            .numbers
                            .held(slot)
                            .or_else(|| session.reader().number(slot))
                    });
                    PendingHostCommand::Share(share(args, node))
                }
                ("scrollBy", [name, Value::Number(x), Value::Number(y)]) => {
                    let Some(id) = name.as_str().filter(|id| !id.is_empty()) else {
                        continue;
                    };
                    let delta = [*x as f32, *y as f32];
                    if !delta.iter().all(|v| v.is_finite()) {
                        continue;
                    }
                    PendingHostCommand::ScrollBy(id.to_owned(), delta.map(f32::to_bits))
                }
                ("openURL", [url]) => {
                    let Some(url) = url.as_str() else { continue };
                    PendingHostCommand::OpenUrl(url.to_owned())
                }
                ("scrollIntoView", args) => {
                    // Revealing a row can move its window without a scene edit.
                    self.view.forget_frames();
                    let Some(command) = reveal(session, args) else {
                        continue;
                    };
                    command
                }
                ("setScheme", [arg, ..]) => {
                    let Some(raw) = arg.as_str() else { continue };
                    let scheme = match raw.trim().to_ascii_lowercase().as_str() {
                        "light" => 1u8,
                        "dark" => 2u8,
                        "system" | "auto" | "" => 0u8,
                        _ => continue,
                    };
                    if let Some(app) = self.window.app.as_ref() {
                        app.set_app_scheme(session_id, scheme);
                    } else {
                        self.window.local_app_scheme = scheme;
                    }
                    PendingHostCommand::SetScheme(scheme)
                }
                ("selectText", [arg]) => {
                    let Some(id) = arg.as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    PendingHostCommand::SelectText(id.to_owned())
                }
                ("focus", [arg, ..]) => {
                    let Some(id) = arg.as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    PendingHostCommand::Focus(id.to_owned())
                }
                ("focus", []) if cfg!(exact_host_appkit) => PendingHostCommand::FocusWindow,
                ("blur", _) => PendingHostCommand::Blur,
                ("hideWindow", []) => PendingHostCommand::HideWindow,
                ("exitFullscreen", []) => PendingHostCommand::ExitFullscreen,
                ("setWindowOpacity", [Value::Number(value)]) => {
                    // Refuse before rounding a value just outside the range back into it.
                    let opacity = if (0.0..=1.0).contains(value) {
                        *value as f32
                    } else {
                        f32::NAN
                    };
                    PendingHostCommand::SetWindowOpacity(opacity.to_bits())
                }
                _ => continue,
            };
            self.window.pending_host_commands.push(command);
        }
    }

    /// Mark mounted element targets before publishing any placement rows.
    /// The host can apply the current snapshot at rest before it takes another.
    pub(super) fn prepare_host_commands(&mut self) {
        self.collect_host_commands(None);
        #[cfg(exact_native)]
        if const { exact_core_plan::PLACES && SELECT & exact_core_plan::WINDOWS != 0 } {
            let Some(pixel) = self.view.places_lists else {
                return;
            };
            let mut targets = None;
            for command in &self.window.pending_host_commands {
                let PendingHostCommand::Reveal(RevealTarget::Element(id), _) = command else {
                    continue;
                };
                let targets = targets.get_or_insert_with(|| self.command_targets(None));
                if let (Some(session), Some(&(_, slot))) = (self.session.as_mut(), targets.get(id))
                {
                    session.reveal_list_ancestors(slot, pixel);
                }
            }
        }
    }

    fn command_targets(
        &self,
        mut ambiguous: Option<&mut alloc::collections::BTreeSet<String>>,
    ) -> alloc::collections::BTreeMap<String, (u32, exact_core::SlotId)> {
        let numbers = &self.view.numbers;
        let mut map = alloc::collections::BTreeMap::new();
        if let Some(session) = self.session.as_ref() {
            let reader = session.reader();
            let mut stack: Vec<_> = self.view.sites.roots.iter().copied().rev().collect();
            while let Some(slot) = stack.pop() {
                if let Some(row) = reader.get(slot) {
                    if let Ok(Some(id)) = row
                        .properties
                        .owned(exact_core::scene_delta::StringProperty::Id)
                    {
                        if let Some(node) = numbers.held(slot).or_else(|| reader.number(slot)) {
                            if let Some(duplicates) =
                                ambiguous.as_deref_mut().filter(|_| map.contains_key(&id))
                            {
                                duplicates.insert(id);
                            } else {
                                map.entry(id).or_insert((node, slot));
                            }
                        }
                    }
                }
                let order = reader.child_order(slot);
                for i in (0..order.len()).rev() {
                    if let Some(child) = order.get(i) {
                        stack.push(child);
                    }
                }
            }
        }
        map
    }

    // Read only the target and its scroll ancestors, from the same scene as the command.
    fn reveal_insets(&mut self, target: exact_core::SlotId) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let core = session.core();
        let reader = session.reader();
        let mut current = Some(target);
        while let Some(slot) = current {
            let Some(layout) = core.layout_output(slot) else {
                break;
            };
            current = layout.parent;
            let margin = slot == target;
            if !margin && !matches!(self.view.sites.site(core, slot), Some((Kind::Scroll, _))) {
                continue;
            }
            let edges = exact_core_plan::native_tables::scroll_edges(core, slot, margin);
            if edges != [0; 4] {
                if let Some(node) = self.view.numbers.held(slot).or_else(|| reader.number(slot)) {
                    self.window
                        .resolved_host_commands
                        .push(HostCommand::RevealInsets(node, edges));
                }
            }
        }
    }

    /// Resolve pending host commands (`focus("id")` against post-projection `id -> node` map)
    /// in exact authored order (`LLP 1258.001` D3).
    pub(super) fn resolve_host_commands(&mut self) {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return;
        }
        self.collect_host_commands(None);
        let pending = core::mem::take(&mut self.window.pending_host_commands);
        if pending.is_empty() {
            return;
        }
        let pictures = pending
            .iter()
            .any(|c| matches!(c, PendingHostCommand::Share(Some(r)) if !r.pictures.is_empty()));
        let mut ambiguous = alloc::collections::BTreeSet::new();
        let needs_ids = pictures
            || pending.iter().any(|c| {
                matches!(
                    c,
                    PendingHostCommand::Focus(_)
                        | PendingHostCommand::SelectText(_)
                        | PendingHostCommand::ScrollBy(..)
                        | PendingHostCommand::Reveal(RevealTarget::Element(_), _)
                )
            });
        let by_id = if needs_ids {
            self.command_targets(pictures.then_some(&mut ambiguous))
        } else {
            alloc::collections::BTreeMap::new()
        };
        for cmd in pending {
            let command = match cmd {
                PendingHostCommand::SetScheme(s) => HostCommand::SetScheme(s),
                PendingHostCommand::Focus(id) => {
                    let Some(&(node, _)) = by_id.get(&id) else {
                        continue;
                    };
                    HostCommand::Focus(node)
                }
                PendingHostCommand::SelectText(id) => {
                    let Some(&(node, _)) = by_id.get(&id) else {
                        continue;
                    };
                    HostCommand::SelectText(node)
                }
                PendingHostCommand::ScrollBy(id, delta) => {
                    let Some(&(node, _)) = by_id.get(&id) else {
                        continue;
                    };
                    HostCommand::ScrollBy(node, delta)
                }
                PendingHostCommand::RevealInsets(..) => {
                    unreachable!("insets resolve after projection")
                }
                PendingHostCommand::Reveal(target, position) => {
                    let node = match target {
                        RevealTarget::Element(id) => by_id.get(&id).copied(),
                        RevealTarget::Row(slot) => self.session.as_ref().and_then(|s| {
                            let reader = s.reader();
                            reader.get(slot)?;
                            let node = self
                                .view
                                .numbers
                                .held(slot)
                                .or_else(|| reader.number(slot))?;
                            Some((node, slot))
                        }),
                    };
                    let Some((node, slot)) = node else { continue };
                    if matches!(position, RevealPosition::Align { .. }) {
                        self.reveal_insets(slot);
                    }
                    HostCommand::Reveal(node, position)
                }
                PendingHostCommand::Share(request) => HostCommand::Share(request.and_then(|r| {
                    let pictures = r
                        .pictures
                        .iter()
                        .map(|id| {
                            if ambiguous.contains(id) {
                                return None;
                            }
                            by_id.get(id).map(|&(node, _)| node)
                        })
                        .collect::<Option<Vec<_>>>()?;
                    Some(Box::new(ShareRequest {
                        origin: r.origin,
                        title: r.title,
                        text: r.text,
                        url: r.url,
                        pictures,
                    }))
                })),
                PendingHostCommand::OpenUrl(url) => HostCommand::OpenUrl(url),
                PendingHostCommand::Blur => HostCommand::Blur,
                PendingHostCommand::FocusWindow => HostCommand::FocusWindow,
                PendingHostCommand::HideWindow => HostCommand::HideWindow,
                PendingHostCommand::SetWindowOpacity(bits) => HostCommand::SetWindowOpacity(bits),
                PendingHostCommand::ExitFullscreen => HostCommand::ExitFullscreen,
            };
            self.window.resolved_host_commands.push(command);
        }
    }
}
