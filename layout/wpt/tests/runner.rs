//! Replay literal style writes in a persistent layout job. Offset reads and
//! checker calls flush pending edits through transactional revalidation.

use crate::{
    ahem::Font,
    compare::{Checks, Reading},
    document::Document,
    input::Files,
    model::{self, LaidOut},
    mutations::{ElementRef, ScriptAction},
    Outcome,
};
use exact_layout::*;
use std::collections::{BTreeMap, BTreeSet};

/// Execute a scripted WPT document (with `doc.actions` non-empty) using real
/// `LayoutJob` incremental transactions and return the combined `Outcome`,
/// `Reading`, layout area, and reading HTML.
pub fn evaluate_scripted(
    doc: &Document<'_>,
    path: &str,
    files: &Files,
    font: &Font<'_>,
    select: impl Fn(&str) -> bool,
) -> Result<(Outcome, Reading, &'static str, String), String> {
    let mut inline_overrides: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();
    let mut attr_overrides: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();

    // Build initial model and start a persistent `LayoutSession`.
    let mut initial_case =
        model::convert_with_overrides(doc, path, files, font, &inline_overrides)?;
    let area = initial_case.area;
    let initial_reading = std::mem::take(&mut initial_case.reading);
    let html_reading = crate::reading::html(doc, &initial_reading);
    let nodes = initial_case.nodes.clone();
    let mut hidden = initial_case.hidden.clone();
    let mut rtl = initial_case.rtl;

    let (mut laid, mut prev_styles) = {
        let styles_snapshot: Vec<BoxStyle> = nodes
            .iter()
            .map(|&k| initial_case.tree().style(k).clone())
            .collect();
        let laid = match initial_case.run() {
            Ok(laid) => laid,
            Err(LayoutRefusal::InvalidLength(_)) => return Err("length out of range".into()),
            Err(reason) => {
                return Ok((
                    Outcome::Refused(format!("{reason:?}")),
                    Reading::default(),
                    area,
                    html_reading,
                ));
            }
        };
        (laid, styles_snapshot)
    };

    // Precompute subtree sizes for checker visit lists.
    let mut subtree = vec![1usize; doc.elements.len()];
    for idx in (1..subtree.len()).rev() {
        if let Some(parent) = doc.elements[idx].parent {
            subtree[parent] += subtree[idx];
        }
    }

    let resolve_target = |t: &ElementRef| -> Result<usize, String> {
        match t {
            ElementRef::Index(index) => Ok(*index),
            ElementRef::FirstClass(class) => doc
                .elements
                .iter()
                .position(|el| {
                    el.attrs.get("class").is_some_and(|names| {
                        names.split(crate::css::space).any(|name| name == class)
                    })
                })
                .ok_or_else(|| "script".to_owned()),
            ElementRef::Body => doc
                .elements
                .iter()
                .position(|el| el.name == "body")
                .ok_or_else(|| "script".to_owned()),
            ElementRef::Id(id) => doc
                .elements
                .iter()
                .position(|el| el.attrs.get("id").map(String::as_str) == Some(id.as_str()))
                .ok_or_else(|| "script".to_owned()),
        }
    };

    let mut dirty = false;
    let mut total = Reading {
        calls: doc.calls,
        ..Reading::default()
    };
    let mut total_visits = 0usize;

    fn relayout_now(
        doc: &Document<'_>,
        path: &str,
        files: &Files,
        font: &Font<'_>,
        nodes: &[NodeKey],
        laid: &mut LaidOut,
        prev_styles: &mut [BoxStyle],
        hidden: &mut Vec<bool>,
        rtl: &mut bool,
        initial_reading: &crate::reading::Styles,
        overrides: &BTreeMap<usize, BTreeMap<String, String>>,
    ) -> Result<Result<(), LayoutRefusal>, String> {
        let updated = model::convert_with_overrides(doc, path, files, font, overrides)?;
        let resize_only = overrides
            .values()
            .all(|props| props.keys().all(|p| p == "font-size"));
        let elements: BTreeSet<_> = nodes.iter().copied().collect();
        for (i, &key) in nodes.iter().enumerate() {
            let new_key = updated.nodes[i];
            if resize_only
                && !initial_reading.replays_resize(&updated.reading, i, overrides.contains_key(&i))
            {
                return Err("script dynamic font".into());
            }
            if updated.tree().text_style(new_key) != laid.job.tree().text_style(key) {
                // The transaction addresses DOM elements. Anonymous and generated
                // boxes would otherwise retain the old text style.
                let elements = doc.elements[i]
                    .children
                    .iter()
                    .filter(|child| matches!(child, crate::document::Child::Element(_)))
                    .count();
                if !resize_only
                    || !updated.verified_font[i]
                    || updated.tree().has_measured_leaf(new_key)
                    || updated.tree().children(new_key).len() != elements
                {
                    return Err("script dynamic font".into());
                }
            }
            // The transaction only targets DOM elements. Anonymous text
            // and generated boxes must keep their original content and style.
            let old = laid.job.tree();
            let new = updated.tree();
            if key != new_key || old.children(key) != new.children(key) {
                return Err("script dynamic structure".into());
            }
            for &child in old.children(key) {
                if !elements.contains(&child)
                    && (old.style(child) != new.style(child)
                        || old.text_style(child) != new.text_style(child)
                        || old.text(child) != new.text(child))
                {
                    return Err("script dynamic structure".into());
                }
            }
            if updated.tree().has_measured_leaf(new_key) != laid.job.tree().has_measured_leaf(key) {
                return Err("script dynamic leaf".into());
            }
            let new_style = updated.tree().style(new_key);
            if *new_style != prev_styles[i] {
                let has_calc = new_style
                    .size
                    .iter()
                    .chain(&new_style.min_size)
                    .chain(&new_style.max_size)
                    .chain(&new_style.margin)
                    .chain(&new_style.padding)
                    .chain(&new_style.inset)
                    .chain(&new_style.gap)
                    .chain([&new_style.flex_basis])
                    .any(|v| matches!(v, LengthValue::Calc(_)));
                if has_calc {
                    return Err("script dynamic calc".into());
                }
            }
        }
        laid.job.set_shaper(Some(Box::new(updated.shaper.clone())));
        laid.job.begin_txn();
        for (i, &key) in nodes.iter().enumerate() {
            let new_key = updated.nodes[i];
            let new_style = updated.tree().style(new_key).clone();
            if new_style != prev_styles[i] {
                laid.job.txn_set_style(key, new_style.clone());
                prev_styles[i] = new_style;
            }
            let new_ts = updated.tree().text_style(new_key).clone();
            if new_ts != *laid.job.tree().text_style(key) {
                laid.job.txn_set_text_style(key, new_ts);
            }
            let text = updated.tree().text(new_key);
            if text != laid.job.tree().text(key) {
                laid.job.txn_set_text(key, text.to_owned());
            }
        }
        *hidden = updated.hidden;
        laid.unverified_rows = updated.unverified_rows;
        *rtl = updated.rtl;
        let root_node = nodes[0];
        let writing = laid.job.tree().style(root_node).writing;
        let vp = if writing.mode.is_vertical() {
            [crate::VIEWPORT[1], crate::VIEWPORT[0]]
        } else {
            crate::VIEWPORT
        };
        let mut space = ConstraintSpace::root(
            vp.map(|px| Available::Definite(crate::parity::unit(px))),
            EnvRevision(1),
        );
        space.writing = writing;
        let solver = match laid.job.tree().style(root_node).display {
            Display::Flex => Solver::Flex,
            Display::Grid => Solver::Grid,
            _ => Solver::Block,
        };
        let slices = LayoutCheckpoints::default();
        let roots = [(root_node, space, solver)];
        let reval_res = {
            let mut fut = laid.job.txn_revalidate_roots(&roots, &slices);
            loop {
                let mut budget = Budget::new(4096);
                match slices.poll(fut.as_mut(), &mut budget) {
                    std::task::Poll::Ready(res) => break res,
                    std::task::Poll::Pending => (),
                }
            }
        };
        while !laid.job.commit_txn(&mut Budget::new(4096)) {}
        match reval_res {
            Ok(_) => {
                laid.root = laid.job.accepted_root().unwrap_or(laid.root);
                Ok(Ok(()))
            }
            Err(LayoutRefusal::InvalidLength(_)) => Err("length out of range".into()),
            Err(reason) => Ok(Err(reason)),
        }
    }

    for action in &doc.actions {
        match action {
            ScriptAction::SetStyle {
                target,
                prop,
                value,
            } => {
                let idx = resolve_target(target)?;
                inline_overrides
                    .entry(idx)
                    .or_default()
                    .insert(prop.clone(), value.clone());
                dirty = true;
            }
            ScriptAction::SetDataAttr {
                target,
                attr,
                value,
            } => {
                let idx = resolve_target(target)?;
                attr_overrides
                    .entry(idx)
                    .or_default()
                    .insert(attr.clone(), value.clone());
            }
            ScriptAction::SetViewportSize {
                target,
                axis,
                deduction,
            } => {
                let mut size = f64::from(crate::VIEWPORT[*axis]);
                if let Some((id, factor)) = deduction {
                    let width = crate::compare::width_difference(doc, &nodes, &hidden, &laid, id)?;
                    size -= f64::from(*factor) * width;
                }
                let attr = ["data-expected-width", "data-expected-height"][*axis];
                attr_overrides
                    .entry(resolve_target(target)?)
                    .or_default()
                    .insert(attr.into(), size.to_string());
            }
            ScriptAction::ForceLayout => {
                if dirty {
                    match relayout_now(
                        doc,
                        path,
                        files,
                        font,
                        &nodes,
                        &mut laid,
                        &mut prev_styles,
                        &mut hidden,
                        &mut rtl,
                        &initial_reading,
                        &inline_overrides,
                    )? {
                        Ok(()) => dirty = false,
                        Err(reason) => {
                            return Ok((
                                Outcome::Refused(format!("{reason:?}")),
                                Reading::default(),
                                area,
                                html_reading,
                            ));
                        }
                    }
                }
            }
            ScriptAction::Check { selectors, .. } => {
                if dirty {
                    match relayout_now(
                        doc,
                        path,
                        files,
                        font,
                        &nodes,
                        &mut laid,
                        &mut prev_styles,
                        &mut hidden,
                        &mut rtl,
                        &initial_reading,
                        &inline_overrides,
                    )? {
                        Ok(()) => dirty = false,
                        Err(reason) => {
                            return Ok((
                                Outcome::Refused(format!("{reason:?}")),
                                Reading::default(),
                                area,
                                html_reading,
                            ));
                        }
                    }
                }
                let indices = doc.select_indices(selectors);
                if let Some(ScriptAction::SetViewportSize { target, .. }) = doc.actions.first() {
                    if !indices.contains(&resolve_target(target)?) {
                        return Err("unchecked target".into());
                    }
                }
                let mut visit_lists = Vec::with_capacity(indices.len());
                for idx in indices {
                    let parent = doc.elements[idx].parent;
                    total_visits += usize::from(parent.is_some()) + subtree[idx];
                    if total_visits > crate::document::MAX_VISITS {
                        return Err("checker visits".into());
                    }
                    total.harness_tests += 1;
                    visit_lists.push(parent.into_iter().chain(idx..idx + subtree[idx]).collect());
                }
                let checks = Checks::from_visits_with_overrides(
                    doc,
                    laid.job.tree(),
                    &nodes,
                    &hidden,
                    &visit_lists,
                    &attr_overrides,
                )?;
                let step = checks.compare(doc, &nodes, &hidden, rtl, &laid, &select)?;
                total.elements += step.elements;
                total.expectations += step.expectations;
                if total.difference.is_none() {
                    total.difference = step.difference;
                }
            }
            ScriptAction::CheckTargets { targets } => {
                if dirty {
                    match relayout_now(
                        doc,
                        path,
                        files,
                        font,
                        &nodes,
                        &mut laid,
                        &mut prev_styles,
                        &mut hidden,
                        &mut rtl,
                        &initial_reading,
                        &inline_overrides,
                    )? {
                        Ok(()) => dirty = false,
                        Err(reason) => {
                            return Ok((
                                Outcome::Refused(format!("{reason:?}")),
                                Reading::default(),
                                area,
                                html_reading,
                            ));
                        }
                    }
                }
                // A generated ID selects one element. A phase class can select
                // several elements, which the checker visits in document order.
                let mut indices: Vec<usize> = targets.iter().map(resolve_target).collect::<Result<
                    Vec<_>,
                    _,
                >>(
                )?;
                indices.sort_unstable();
                indices.dedup();
                let mut visit_lists = Vec::with_capacity(indices.len());
                for idx in indices {
                    let parent = doc.elements[idx].parent;
                    total_visits += usize::from(parent.is_some()) + subtree[idx];
                    if total_visits > crate::document::MAX_VISITS {
                        return Err("checker visits".into());
                    }
                    total.harness_tests += 1;
                    visit_lists.push(parent.into_iter().chain(idx..idx + subtree[idx]).collect());
                }
                let checks = Checks::from_visits_with_overrides(
                    doc,
                    laid.job.tree(),
                    &nodes,
                    &hidden,
                    &visit_lists,
                    &attr_overrides,
                )?;
                let step = checks.compare(doc, &nodes, &hidden, rtl, &laid, &select)?;
                total.elements += step.elements;
                total.expectations += step.expectations;
                if total.difference.is_none() {
                    total.difference = step.difference;
                }
            }
        }
    }

    let outcome = total
        .difference
        .clone()
        .map_or(Outcome::Matched, Outcome::Differs);
    Ok((outcome, total, area, html_reading))
}
