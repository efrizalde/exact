use super::*;
use exact_core::{
    scene_delta::{ReaderProjection, StringProperty},
    scene_names::NodeNumbers,
    SlotId,
};
use exact_core_plan::host_facts::NATIVE_SHARE;
use exact_plan::Value;
use HostCommand::*;

#[derive(Debug, PartialEq, Eq)]
pub enum EditorCommand {
    Select,
    Range { offsets: [u32; 2], backward: bool },
    Replace(Box<TextReplacement>),
}

impl EditorCommand {
    pub fn read(name: &str, args: &[Value]) -> Option<(String, Self)> {
        use exact_core_plan::TextMethod;
        let method = exact_core_plan::text_method(name)?;
        let (id, args) = args.split_first()?;
        let id = id.as_str().filter(|s| !s.is_empty())?;
        let edit = match (method, args) {
            (TextMethod::Select, []) => Self::Select,
            (TextMethod::SelectionRange, [Value::Number(a), Value::Number(b), tail @ ..])
                if a.is_finite() && b.is_finite() && *a >= 0. && *b >= 0. =>
            {
                Self::Range {
                    offsets: [a.min(*b) as u32, *b as u32],
                    backward: range_mode(tail)? == RangeMode::Backward,
                }
            }
            (TextMethod::RangeText, args) => Self::Replace(replacement(args)?),
            _ => return None,
        };
        Some((id.to_owned(), edit))
    }
}

fn element_command(name: &str, args: &[Value]) -> Option<PendingHostCommand> {
    let (id, args) = args.split_first()?;
    let id = id.as_str().filter(|s| !s.is_empty())?.to_owned();
    match (name, args) {
        ("focus", _) => Some(Focus(id)),
        ("selectText", []) => Some(SelectText(id)),
        ("setSelectionRange", [Value::Number(a), Value::Number(b), tail @ ..])
            if a.is_finite() && b.is_finite() =>
        {
            Some(TextRange(
                id,
                Box::new(crate::TextRange {
                    offsets: [*a, *b].map(selection_offset),
                    mode: range_mode(tail)?,
                    generation: 0,
                    revision: 0,
                }),
            ))
        }
        ("setRangeText", args) => Some(ReplaceText(id, replacement(args)?)),
        ("scrollBy", [Value::Number(x), Value::Number(y)]) => {
            let delta = [*x as f32, *y as f32];
            delta
                .iter()
                .all(|v| v.is_finite())
                .then(|| ScrollBy(id, delta.map(f32::to_bits)))
        }
        _ => None,
    }
}

fn optional_word<'a>(args: &'a [Value], default: &'a str) -> Option<&'a str> {
    match args {
        [] => Some(default),
        [value] => value.as_str(),
        _ => None,
    }
}

fn range_mode(args: &[Value]) -> Option<RangeMode> {
    match optional_word(args, "none")? {
        "none" => Some(RangeMode::None),
        "forward" => Some(RangeMode::Forward),
        "backward" => Some(RangeMode::Backward),
        _ => None,
    }
}

// Web IDL converts an unsigned long before HTML checks range order.
fn selection_offset(value: f64) -> u32 {
    value.trunc().rem_euclid(4_294_967_296.0) as u32
}

fn replacement(args: &[Value]) -> Option<Box<TextReplacement>> {
    let (text, rest) = args.split_first()?;
    let (range, mode) = match rest {
        [] => (None, "preserve"),
        [Value::Number(start), Value::Number(end), mode @ ..]
            if start.is_finite() && end.is_finite() && *start >= 0.0 && start <= end =>
        {
            let range = if cfg!(exact_host_appkit) {
                [*start, *end].map(selection_offset)
            } else {
                [*start as u32, *end as u32]
            };
            if range[0] > range[1] {
                return None;
            }
            (Some(range), optional_word(mode, "preserve")?)
        }
        _ => return None,
    };
    let selection = match mode {
        "preserve" => ReplacementSelection::Preserve,
        "select" => ReplacementSelection::Select,
        "start" => ReplacementSelection::Start,
        "end" => ReplacementSelection::End,
        _ => return None,
    };
    Some(Box::new(TextReplacement {
        text: text.as_str()?.to_owned(),
        range,
        selection,
    }))
}

fn page_zoom(value: f64) -> u64 {
    // Preserve an invalid dynamic argument for the issuing window to refuse.
    if !value.is_finite() || value <= 0.0 {
        return f64::NAN.to_bits();
    }
    // An accumulated step around Actual Size must not create fractional overflow (LLP 1021).
    [0.5, 0.75, 0.85, 1., 1.15, 1.25, 1.5, 1.75, 2., 2.5, 3.]
        .into_iter()
        .find(|step| (value - step).abs() <= 1e-9)
        .unwrap_or_else(|| value.clamp(0.25, 5.0))
        .to_bits()
}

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

pub(super) fn alignment(block: &Value, inline: &Value) -> [u8; 2] {
    let align = |v: &Value, default| match v.as_str() {
        Some("start") => 0,
        Some("center") => 1,
        Some("end") => 2,
        Some("nearest") => 3,
        _ => default,
    };
    [align(block, 0), align(inline, 3)]
}

fn reveal<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    args: &[Value],
) -> Option<PendingHostCommand> {
    let options = |block: &Value, inline: &Value, behavior: &Value| {
        let [block, inline] = alignment(block, inline);
        RevealPosition::Align {
            block,
            inline,
            smooth: behavior.as_str() == Some("smooth"),
        }
    };
    let (target, position) = match args {
        [name, block, inline, behavior] if !cfg!(exact_list_reveals) => (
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
    Some(Reveal(target, position))
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Deliver reveals and focus in action order with the frame. URLs still
    /// wait for acknowledgement and the account check.
    #[cfg(any(exact_list_reveals, exact_field_commands))]
    pub fn take_scene_commands(&mut self, shown: Acknowledgement, out: &mut Vec<HostCommand>) {
        if let Some((ack, commands)) = &mut self.window.in_flight_host_commands {
            if *ack == shown {
                out.extend(commands.extract_if(.., |c| match c {
                    Reveal(..) | RevealInsets(..) => cfg!(exact_list_reveals),
                    Focus(_) | Blur => cfg!(exact_field_commands),
                    _ => false,
                }));
            }
        }
    }

    /// Drain host commands in order (LLP 1258.001 D3).
    pub(super) fn collect_host_commands(&mut self, origin: Option<exact_core::SlotId>) {
        if const { SELECT & exact_core_plan::HOST_COMMANDS == 0 } {
            return;
        }
        // The authored viewport settles element and keyed list reveals itself.
        let authored = self.authored_test();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let apple = cfg!(any(exact_host_appkit, target_os = "ios"));
        let hostless_lists = Self::HOST_REVEALS && session.hostless_lists();
        let drained = session.drain_command_overloads(|name, n| {
            if name == "scrollIntoView" && (authored || (hostless_lists && n == 7)) {
                return false;
            }
            matches!(name, "setScheme" | "focus" | "blur")
                || (NATIVE_SHARE && name == "share")
                || (apple
                    && (matches!(name, "selectText" | "setRangeText")
                        || (Self::HOST_REVEALS && name == "scrollBy" && n == 3)))
                || ((apple || exact_core_plan::ANDROID_URL_BRIDGE) && name == "openURL" && n == 1)
                || (Self::HOST_REVEALS && name == "scrollIntoView")
                || (cfg!(exact_host_appkit)
                    && (exact_core_plan::appkit_command(name)
                        || matches!(name, "setSelectionRange" | "removeAllRanges")))
        });
        let session_id = self.view.scene.session();
        for (name, args) in drained {
            let command = match (name.as_str(), args.as_slice()) {
                ("share", args) if NATIVE_SHARE => {
                    let node = origin.and_then(|slot| {
                        self.view
                            .numbers
                            .held(slot)
                            .or_else(|| session.reader().number(slot))
                    });
                    Share(share(args, node))
                }
                ("openURL", [url]) => {
                    let Some(url) = url.as_str() else { continue };
                    OpenUrl(url.to_owned())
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
                    SetScheme(scheme)
                }
                ("focus", []) if cfg!(exact_host_appkit) => FocusWindow,
                ("removeAllRanges", []) => RemoveAllRanges,
                ("blur", _) => Blur,
                ("hideWindow", []) => HideWindow,
                ("exitFullscreen", []) => ExitFullscreen,
                (exact_core_plan::PAGE_ZOOM_COMMAND, [Value::Number(value)]) => {
                    SetPageZoom(page_zoom(*value))
                }
                ("setWindowOpacity", [Value::Number(value)]) => {
                    // Refuse before rounding a value just outside the range back into it.
                    let opacity = if (0.0..=1.0).contains(value) {
                        *value as f32
                    } else {
                        f32::NAN
                    };
                    SetWindowOpacity(opacity.to_bits())
                }
                (name, args) => {
                    let command = match name {
                        "scrollIntoView" => {
                            // Revealing a row can move its window without a scene edit.
                            self.view.forget_frames();
                            reveal(session, args)
                        }
                        _ => element_command(name, args),
                    };
                    let Some(command) = command else { continue };
                    command
                }
            };
            self.window.pending_host_commands.push(command);
        }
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
                        .push(RevealInsets(node, edges));
                }
            }
        }
    }

    pub(super) fn command_targets<'a>(
        &self,
        reader: &'a ReaderProjection,
        numbers: &'a NodeNumbers,
    ) -> impl Iterator<Item = (String, u32, SlotId)> + 'a {
        self.mounted_slots(reader).filter_map(move |slot| {
            let row = reader.get(slot)?;
            let id = row.properties.owned(StringProperty::Id).ok()??;
            let node = numbers.held(slot).or_else(|| reader.number(slot))?;
            Some((id, node, slot))
        })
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
            .any(|c| matches!(c, Share(Some(r)) if !r.pictures.is_empty()));
        let mut ambiguous = alloc::collections::BTreeSet::new();
        let needs_ids = pictures
            || pending.iter().any(|c| {
                matches!(
                    c,
                    Focus(_)
                        | SelectText(_)
                        | TextRange(..)
                        | ReplaceText(..)
                        | ScrollBy(..)
                        | Reveal(RevealTarget::Element(_), _)
                )
            });
        let mut by_id = alloc::collections::BTreeMap::new();
        if let Some(session) = self.session.as_ref().filter(|_| needs_ids) {
            for (id, node, slot) in self.command_targets(&session.reader(), &self.view.numbers) {
                if pictures && by_id.contains_key(&id) {
                    ambiguous.insert(id);
                } else {
                    by_id.entry(id).or_insert((node, slot));
                }
            }
        }
        let node = |id: &str| by_id.get(id).map(|&(node, _)| node);
        for cmd in pending {
            let command = match cmd {
                Focus(id) => node(&id).map(Focus),
                SelectText(id) => node(&id).map(SelectText),
                RemoveAllRanges => Some(RemoveAllRanges),
                TextRange(id, mut range) => node(&id).and_then(|n| {
                    let scene = self.view.scene.snapshot();
                    range.generation = scene.item(n)?.node.generation;
                    range.revision = scene.header.revision;
                    Some(TextRange(n, range))
                }),
                ReplaceText(id, edit) => node(&id).map(|n| ReplaceText(n, edit)),
                ScrollBy(id, delta) => node(&id).map(|n| ScrollBy(n, delta)),
                RevealInsets(..) => {
                    unreachable!("insets resolve after projection")
                }
                Reveal(target, position) => {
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
                    Some(Reveal(node, position))
                }
                Share(request) => Some(Share(request.and_then(|r| {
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
                }))),
                OpenUrl(url) => Some(OpenUrl(url)),
                SetScheme(s) => Some(SetScheme(s)),
                Blur => Some(Blur),
                FocusWindow => Some(FocusWindow),
                HideWindow => Some(HideWindow),
                SetPageZoom(bits) => Some(SetPageZoom(bits)),
                SetWindowOpacity(bits) => Some(SetWindowOpacity(bits)),
                ExitFullscreen => Some(ExitFullscreen),
            };
            self.window.resolved_host_commands.extend(command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_zoom_bounds_and_menu_steps_preserve_custom_factors() {
        for (value, expected) in [
            (f64::MIN_POSITIVE, 0.25),
            (0.75, 0.75),
            (1.0, 1.0),
            (1.25, 1.25),
            (1. + 9e-10, 1.),
            (1. - 2e-9, 1. - 2e-9),
            (1.15 - 1e-12, 1.15),
            (f64::MAX, 5.0),
        ] {
            assert_eq!(f64::from_bits(page_zoom(value)), expected);
        }
        for invalid in [0., -1., f64::INFINITY, f64::NAN] {
            assert!(f64::from_bits(page_zoom(invalid)).is_nan());
        }
    }
}
