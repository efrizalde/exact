//! A selection changes a checkpoint without running an app turn.
use super::State;
use crate::{Carries, Provenance, Resolved};
use exact_engine_api::{Answered, Question};
use exact_session_host::selection::{
    Absence, Identity, Place, PresentedNode, Query, Selected, Selection, SourceIdentity,
    StaleSelection, Target,
};

struct Edit {
    after: (usize, usize),
    digest: u64,
    mount: Option<Identity>,
    outer: Vec<u32>,
    caller_graph: Option<String>,
    plan_digest: Option<[u8; 32]>,
}

#[derive(Default)]
pub(super) struct History(Vec<Edit>);

impl History {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn truncate(&mut self, count: usize) {
        self.0.truncate(count);
    }

    pub(super) fn current(&self) -> Option<&Identity> {
        self.0.last().and_then(|edit| edit.mount.as_ref())
    }

    fn push(
        &mut self,
        after: (usize, usize),
        mount: Option<Identity>,
        outer: Vec<u32>,
        caller_graph: Option<String>,
        plan_digest: Option<[u8; 32]>,
    ) {
        let prior = self.0.last().map_or(0, |edit| edit.digest);
        let digest = crate::digest(prior, format!("{after:?} {mount:?}").as_bytes());
        let digest = outer.iter().fold(digest, |digest, id| {
            crate::digest(digest, &id.to_le_bytes())
        });
        let digest = caller_graph.as_deref().map_or(digest, |revision| {
            crate::digest(digest, revision.as_bytes())
        });
        self.0.push(Edit {
            after,
            digest,
            mount,
            outer,
            caller_graph,
            plan_digest,
        });
    }

    pub(super) fn before(&self, at: (usize, usize)) -> usize {
        self.0.partition_point(|edit| edit.after < at)
    }

    pub(super) fn includes(&self, at: (usize, usize), count: usize) -> bool {
        let after = self.0.partition_point(|edit| edit.after <= at);
        (self.before(at)..=after).contains(&count)
    }

    pub(super) fn checkpoint(&self, (turns, digest): (u64, u64), count: usize) -> String {
        let digest = match count.checked_sub(1) {
            Some(index) => crate::digest(digest, &self.0[index].digest.to_le_bytes()),
            None => digest,
        };
        crate::api::checkpoint(turns + count as u64, digest)
    }
}

impl<E: Carries + Resolved + Provenance> State<E> {
    pub(super) fn locate_mounted(
        &self,
        mut place: exact_session_host::SourcePosition,
        revision: &str,
    ) -> Result<crate::api::Answer, crate::api::Refused> {
        let refuse = |message| crate::api::Refused::new(crate::api::Code::EditRefused, message);
        if revision.starts_with("contract:") {
            let current = self
                .engine
                .development_locations()
                .and_then(|(table, _)| table.contract_revision());
            if current != Some(revision) {
                return Err(refuse(format!(
                    "{}: the source differs from the mounted publication; reopen the app",
                    place.file
                )));
            }
        } else if !revision.is_empty() {
            self.authored()
                .map_err(refuse)?
                .verify(revision, &place.file)
                .map_err(refuse)?;
        }
        place.resolve_column(|file| self.authored().ok()?.text(file));
        Ok(crate::api::Answer::Located(self.engine.mounted_at(&place)))
    }

    pub(super) fn style_selection(
        &mut self,
    ) -> Result<(String, crate::edit::SelectedSite), exact_diag::Diagnostic> {
        use crate::edit::{held, no_selection, selected_site};
        let selected =
            held(self.select(Query::Current).map_err(no_selection)?).map_err(no_selection)?;
        let expected = selected.presented_node().map_err(no_selection)?;
        let exact_session_host::Answered::Inspected { file, site } =
            self.read_selected(&expected, None).map_err(no_selection)?
        else {
            unreachable!("a selected declaration answers its authored site")
        };
        let app = self
            .app
            .as_deref()
            .ok_or_else(|| no_selection("The session holds no app"))?;
        let held = self.mounted_identity(&selected).map_err(no_selection)?;
        let (label, mut site) = selected_site(app, selected, file, &site, None)?;
        site.held = Some(held);
        Ok((label, site))
    }

    pub(super) fn show(
        &mut self,
        target: Option<String>,
    ) -> Result<Option<(Vec<String>, Selection)>, String> {
        let texts = match target {
            None => self.engine.screen()?,
            Some(test_id) => {
                let read = (|| {
                    let Ok(Answered::Node(Some(node))) =
                        self.engine.sync(Question::Find { test_id })
                    else {
                        return Ok(None);
                    };
                    match self.engine.sync(Question::Text { node }) {
                        Ok(Answered::Texts(texts)) => Ok(Some(texts)),
                        other => Err(format!("the node did not answer its texts: {other:?}")),
                    }
                })();
                self.absorb(None);
                let Some(texts) = read? else {
                    return Ok(None);
                };
                texts
            }
        };
        let selection = self.select(Query::Current)?;
        Ok(Some((texts, selection)))
    }

    fn shifted_selection(
        &self,
    ) -> Result<Option<(Identity, Option<&str>, Option<[u8; 32]>)>, StaleSelection> {
        let Some(recorded) = self.selection.0.last() else {
            return Ok(None);
        };
        let Some(mut identity) = recorded.mount.clone() else {
            return Ok(None);
        };
        let mut caller_graph = recorded.caller_graph.as_deref();
        let edits = self
            .source_shifts
            .partition_point(|(after, _)| *after <= recorded.after.1);
        for (_, shift) in &self.source_shifts[edits..] {
            // An edit made through this selection proved it at the edit's own sources,
            // which may differ from the recorded ones only in comments.
            if let Some((held, graph)) = shift.held() {
                identity = held.clone();
                caller_graph = graph.as_deref();
            }
            caller_graph = caller_graph.map(|revision| shift.advance_graph(revision));
            shift.apply(&mut identity)?;
        }
        Ok(Some((identity, caller_graph, recorded.plan_digest)))
    }

    pub(super) fn select(&mut self, query: Query) -> Result<Selection, String> {
        let current = self.selection.current();
        let mut changed_graph = None;
        let mut plan_digest = None;
        let (target, held) = match query {
            Query::Select(target) => (Some(target), None),
            Query::Current => {
                let (mut identity, caller_graph, selected_plan) = match self.shifted_selection() {
                    Ok(Some(held)) => held,
                    Ok(None) => return Ok(Selection::unselected()),
                    Err(stale) => return Ok(Selection::Stale(stale)),
                };
                plan_digest = selected_plan;
                let sources = self.authored()?;
                let changed =
                    caller_graph.filter(|revision| *revision != sources.contract_revision());
                if let Some((revision, caller)) = changed.zip(identity.call.as_ref()) {
                    changed_graph = Some(StaleSelection::use_changed(
                        &caller.place,
                        revision,
                        sources.contract_revision(),
                    ));
                }
                identity.place = match sources.resolve(&identity) {
                    Ok(place) => place,
                    Err(stale) => return Ok(Selection::Stale(stale)),
                };
                (None, Some(identity))
            }
            Query::Deselect => {
                if current.is_some() {
                    self.selection.push(
                        (self.journal.len(), self.between.len()),
                        None,
                        Vec::new(),
                        None,
                        None,
                    );
                }
                return Ok(Selection::unselected());
            }
        };
        self.selected_node(target.as_ref(), held.as_ref(), changed_graph, plan_digest)
    }

    fn remember_selection(&mut self, selected: &Selected, outer: Vec<u32>) -> Result<(), String> {
        let (identity, caller_graph) = self.mounted_identity(selected)?;
        let plan_digest = identity
            .use_id
            .and_then(|_| self.engine.development_locations())
            .map(|(table, _)| table.plan_digest());
        if !self.selection.0.last().is_some_and(|last| {
            last.mount.as_ref() == Some(&identity)
                && last.outer == outer
                && last.caller_graph == caller_graph
                && last.plan_digest == plan_digest
        }) {
            self.selection.push(
                (self.journal.len(), self.between.len()),
                Some(identity),
                outer,
                caller_graph,
                plan_digest,
            );
        }
        Ok(())
    }

    /// The authored identity of a mounted selection at the current sources, with the
    /// graph revision its caller was proved against.
    pub(super) fn mounted_identity(
        &self,
        selected: &Selected,
    ) -> Result<(Identity, Option<String>), String> {
        let sources = self.authored()?;
        let mut identity = sources
            .identity(
                selected.place.clone(),
                selected
                    .node
                    .keys
                    .clone()
                    .expect("a selected node has row keys"),
                selected.node.test_id.as_deref(),
            )
            .ok_or("the declaration's source is absent; reopen the app")?;
        identity.use_id = selected.node.use_id;
        if let Some(use_id) = identity.use_id {
            let caller = self
                .engine
                .development_locations()
                .and_then(|locations| caller_place(locations, use_id))
                .and_then(|place| sources.caller(place))
                .ok_or("the component use has no authored site; reopen the app")?;
            identity.call = Some(caller);
            identity.enclosing = self.enclosing_callers(use_id)?;
        }
        let caller_graph = identity
            .use_id
            .map(|_| sources.contract_revision().to_owned());
        Ok((identity, caller_graph))
    }

    fn enclosing_callers(&self, use_id: u32) -> Result<Option<Vec<SourceIdentity>>, String> {
        let sources = self.authored()?;
        Ok(self.engine.enclosing_callers(use_id).and_then(|places| {
            places
                .into_iter()
                .map(|place| sources.caller(place))
                .collect()
        }))
    }

    fn authored(&self) -> Result<&crate::authored::Sources, String> {
        self.authored
            .as_ref()
            .ok_or("the engine has no app source; open in an app directory")?
            .as_ref()
            .map_err(Clone::clone)
    }

    fn selected_node(
        &mut self,
        target: Option<&Target>,
        held: Option<&Identity>,
        changed_graph: Option<StaleSelection>,
        plan_digest: Option<[u8; 32]>,
    ) -> Result<Selection, String> {
        while self.engine.run() != exact_engine_api::Verdict::Idle {}
        self.absorb(None);
        let Some(locations) = self.engine.development_locations() else {
            return Ok(Selection::Absent {
                reason: Absence::NotMounted,
            });
        };
        let (table, _) = locations;
        let use_id = match held {
            Some(identity) => {
                match self.held_use(identity, locations, changed_graph, plan_digest)? {
                    Ok(id) => id,
                    Err(stale) => return Ok(Selection::Stale(stale)),
                }
            }
            None => None,
        };
        #[cfg(test)]
        if self.seed_selection_rescan {
            let _ = self.engine.resolved()?;
        }
        let scene = self.engine.selection_scene();
        let (keys, place, use_id, path) = if let Some(target) = target {
            let mut candidates = scene.iter().filter(|(node, _, _)| target.matches(node));
            let (picked, _, outer) = match (candidates.next(), candidates.next()) {
                (None, _) => {
                    return Ok(Selection::Absent {
                        reason: Absence::NotMounted,
                    })
                }
                (Some(_), Some(_)) => {
                    return Ok(Selection::Absent {
                        reason: Absence::Ambiguous,
                    })
                }
                (Some(picked), None) => picked,
            };
            let at = table
                .get(0, picked.site)
                .ok_or("node has no authored site; open a development build")?;
            let [start, end] = at.range;
            let place = Place {
                file: at.path.clone(),
                start,
                end,
            };
            let keys = picked
                .keys
                .clone()
                .ok_or("the selected node has no row keys; reopen the app")?;
            (keys, place, picked.use_id, Some(outer.clone()))
        } else {
            let held = held.expect("a current read carries a declaration");
            // Only a unique authored expansion can follow a renumbered plan.
            // held_use has already rejected a changed plan for a shared expansion.
            let outer = self
                .selection
                .0
                .last()
                .filter(|_| held.enclosing.is_none())
                .map(|edit| edit.outer.clone());
            (held.keys.clone(), held.place.clone(), use_id, outer)
        };
        let sites: std::collections::HashSet<_> = table
            .node_locations()
            .filter_map(|(id, at)| {
                #[cfg(test)]
                self.count_selection_work(0);
                (at.path == place.file && at.range == [place.start, place.end]).then_some(id)
            })
            .collect();
        let mut picked = None;
        let mut matching_ancestry = std::collections::HashSet::new();
        // Preorder lets a generated descendant inherit the match of its authored ancestor.
        for (node, parent, outer) in scene {
            #[cfg(test)]
            self.count_selection_work(1);
            let matches = node.use_id == use_id
                && path.as_ref().is_none_or(|wanted| *wanted == outer)
                && node.keys.as_ref() == Some(&keys)
                && sites.contains(&node.site);
            let nested = parent.is_some_and(|id| matching_ancestry.contains(&id));
            if nested || matches {
                matching_ancestry.extend(node.node);
            }
            if matches && !nested && picked.replace((node, outer)).is_some() {
                return Ok(Selection::Absent {
                    reason: Absence::Ambiguous,
                });
            }
        }
        let Some((node, outer)) = picked else {
            return Ok(Selection::Absent {
                reason: Absence::NotMounted,
            });
        };
        if node.node.is_none() {
            return Err("the node has no mounted identity; rebuild with development sites".into());
        }
        let selected = Selected {
            node,
            place,
            source_revision: self.authored()?.revision().to_owned(),
            presented_revision: self.seen.presented,
        };
        if target.is_some() {
            self.remember_selection(&selected, outer)?;
        }
        Ok(Selection::Mounted(selected))
    }

    fn held_use(
        &self,
        held: &Identity,
        locations: crate::DevelopmentLocations<'_>,
        changed_graph: Option<StaleSelection>,
        plan_digest: Option<[u8; 32]>,
    ) -> Result<Result<Option<u32>, StaleSelection>, String> {
        let Some(caller) = &held.call else {
            return Ok(Ok(held.use_id));
        };
        if changed_graph.is_none()
            && plan_digest == Some(locations.0.plan_digest())
            && held
                .use_id
                .and_then(|id| caller_place(locations, id))
                .as_ref()
                == Some(&caller.place)
        {
            return Ok(Ok(held.use_id));
        }
        let sources = self.authored()?;
        let stale = changed_graph.unwrap_or_else(|| {
            StaleSelection::use_changed(
                &caller.place,
                &caller.revision,
                sources
                    .file_revision(&caller.place.file)
                    .unwrap_or("missing"),
            )
        });
        let Some(uses) = locations.1 else {
            return Ok(Err(stale));
        };
        let mut matching = uses.calls().enumerate().filter_map(|(id, (path, range))| {
            #[cfg(test)]
            self.count_selection_work(0);
            (path == std::path::Path::new(&caller.place.file)
                && range == [caller.place.start, caller.place.end])
            .then_some(id as u32)
        });
        let (Some(id), None) = (matching.next(), matching.next()) else {
            return Ok(Err(stale));
        };
        let current = self.enclosing_callers(id)?;
        let saved = held.enclosing.as_deref();
        if !saved.zip(current.as_ref()).is_some_and(|(saved, current)| {
            saved.len() == current.len()
                && saved.iter().zip(current).all(|(old, new)| {
                    if old.revision == new.revision {
                        old.place == new.place
                    } else {
                        old.place.file == new.place.file
                            && old.slice.is_some()
                            && old.slice == new.slice
                    }
                })
        }) {
            return Ok(Err(stale));
        }
        Ok(Ok(Some(id)))
    }

    pub(super) fn read_selected(
        &mut self,
        expected: &PresentedNode,
        property: Option<&str>,
    ) -> Result<exact_session_host::Answered, String> {
        use exact_session_host::Answered as Read;
        while self.engine.run() != exact_engine_api::Verdict::Idle {}
        self.absorb(None);
        if self.seen.presented != expected.presented
            || self.authored()?.revision() != expected.source_revision
        {
            return Err(
                "the presentation changed while reading the selection; read it again".into(),
            );
        }
        if !self
            .engine
            .scene()
            .iter()
            .any(|node| expected.matches(node))
        {
            return Err(
                "the selected node changed while reading it; select a mounted declaration".into(),
            );
        }
        if let Some(property) = property {
            exact_style::style_property(property)?;
            return self
                .engine
                .style_trace(expected.node, property)
                .map(Read::StyleTrace);
        }
        let (file, site, _) = self.site_of(expected.node)?;
        Ok(Read::Inspected { file, site })
    }

    pub(super) fn published_site(
        &mut self,
        target: String,
    ) -> Result<(String, exact_engine_api::Site, String), String> {
        let result = (|| {
            let Ok(Answered::Node(Some(node))) = self.engine.sync(Question::Find {
                test_id: target.clone(),
            }) else {
                return Err(format!(
                    "no node has test id `{target}`; inspect a mounted test id"
                ));
            };
            let (file, site, _) = self.site_of(node)?;
            Ok((file, site, self.authored()?.revision().into()))
        })();
        self.absorb(None);
        result
    }

    #[cfg(test)]
    fn count_selection_work(&self, dimension: usize) {
        let mut work = self.selection_work.get();
        work[dimension] += 1;
        self.selection_work.set(work);
    }

    fn site_of(
        &mut self,
        node: u32,
    ) -> Result<(String, exact_engine_api::Site, Option<Place>), String> {
        #[cfg(test)]
        self.count_selection_work(2);
        let Ok(Answered::Site(site)) = self.engine.sync(Question::Site { node }) else {
            return Err("node has no authored site; open a development build".into());
        };
        let Ok(Answered::Texts(files)) = self.engine.sync(Question::Sources) else {
            return Err("source lookup refused; open a development build".into());
        };
        let file = files
            .get(site.source.file as usize)
            .ok_or("the site's source is absent; reopen the app")?
            .clone();
        let call = site
            .instance
            .as_ref()
            .map(|call| {
                let source = &call.source;
                Ok::<_, String>(Place {
                    file: files
                        .get(source.file as usize)
                        .ok_or("the caller's source is absent; reopen the app")?
                        .clone(),
                    start: source.start,
                    end: source.end,
                })
            })
            .transpose()?;
        Ok((file, site, call))
    }
}

fn caller_place((table, uses): crate::DevelopmentLocations<'_>, id: u32) -> Option<Place> {
    let id = exact_plan::ComponentUsesId(id);
    let (path, [start, end]) = match uses {
        Some(uses) => uses.get(id)?,
        None => {
            let at = table.component_use(id)?;
            (std::path::Path::new(&at.path), at.range)
        }
    };
    Some(Place {
        file: path.to_str()?.into(),
        start,
        end,
    })
}
