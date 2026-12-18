use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

// Covered rows keep their accepted lexical values. Their fixed style is read at the DOM write.
pub(crate) fn retained(flat: bool) -> String {
    let (name, site) = if flat {
        (" retainedRegion", ",site")
    } else {
        ("", "")
    };
    format!(
        "function{name}(id,key,visible,version,compute,members{site}){{\nreturn region(id,key,visible||(typeof hostReading!=='undefined'&&hostReading&&regionCache.has(id+'|'+key)),version,compute,members{site});\n}}"
    )
}

type StoredScripts = BTreeMap<String, ([String; 5], Option<crate::tab_keys::Script>)>;

#[derive(Clone)]
pub(crate) enum EditScripts {
    Store(Arc<StoredScripts>),
    Compare {
        installed: Arc<StoredScripts>,
        seen: BTreeMap<String, bool>,
        bytes: usize,
    },
}

impl Default for EditScripts {
    fn default() -> Self {
        Self::Store(Arc::default())
    }
}

impl EditScripts {
    pub fn route(
        &mut self,
        file: &str,
        parts: [&str; 5],
        tab_keys: Option<crate::tab_keys::Script>,
    ) {
        match self {
            Self::Store(scripts) => {
                Arc::make_mut(scripts).insert(file.into(), (parts.map(str::to_owned), tab_keys));
            }
            Self::Compare {
                installed,
                seen,
                bytes,
            } => {
                let same = installed.get(file).is_some_and(|(old, keys)| {
                    old.iter().zip(parts).all(|(old, part)| old == part) && *keys == tab_keys
                });
                seen.insert(file.into(), same);
                *bytes += parts.iter().map(|part| part.len()).sum::<usize>();
            }
        }
    }

    fn against(&self) -> Self {
        let Self::Store(installed) = self else {
            unreachable!("an installed shape holds its scripts");
        };
        Self::Compare {
            installed: installed.clone(),
            seen: BTreeMap::new(),
            bytes: 0,
        }
    }

    fn matches(&self, candidate: &Self) -> bool {
        match (self, candidate) {
            (Self::Store(installed), Self::Store(candidate)) => installed == candidate,
            (
                Self::Store(installed),
                Self::Compare {
                    installed: baseline,
                    seen,
                    ..
                },
            ) => {
                Arc::ptr_eq(installed, baseline)
                    && seen.len() == installed.len()
                    && seen.values().all(|same| *same)
            }
            _ => false,
        }
    }

    fn work(&self) -> (usize, usize, usize) {
        match self {
            Self::Store(scripts) => {
                let bytes = scripts
                    .values()
                    .flat_map(|(parts, _)| parts)
                    .map(String::len)
                    .sum();
                (scripts.len(), bytes, bytes)
            }
            Self::Compare { seen, bytes, .. } => (seen.len(), *bytes, 0),
        }
    }
}

#[derive(Clone)]
struct Shape {
    shadow: Arc<crate::census::ShadowEdit>,
    mode_css: BTreeMap<String, String>,
    sheets: BTreeMap<String, String>,
    scripts: EditScripts,
    paired_documents: std::collections::BTreeSet<String>,
    environment: String,
    has_omitted_styles: bool,
}

impl Shape {
    fn installed(mut self) -> Self {
        if let EditScripts::Compare { installed, .. } = self.scripts {
            self.scripts = EditScripts::Store(installed);
        }
        self
    }

    fn same_scripts(&self, other: &Self) -> bool {
        self.environment == other.environment
            && self.mode_css == other.mode_css
            && self.scripts.matches(&other.scripts)
    }

    fn sheet_change(&self, candidate: &Self) -> Result<Option<String>, String> {
        if self.sheets == candidate.sheets {
            return Ok(None);
        }
        if self.sheets.len() != 1 || self.sheets.keys().ne(candidate.sheets.keys()) {
            return Err("The edit changes stylesheets across documents; reopen the page on the edited source".into());
        }
        Ok(candidate
            .sheets
            .values()
            .next()
            .map(|css| crate::output::document_sheet(css)))
    }
    fn pair_color(&self, scheme: &str) -> Result<Option<Self>, String> {
        if !self.sheets.is_empty()
            && self
                .sheets
                .keys()
                .all(|file| self.paired_documents.contains(file))
        {
            return Ok(None);
        }
        if self.sheets.len() != 1 {
            return Err("The paired colour changes the scheme across documents; author it in Forma and reopen the page".into());
        }
        let mut next = self.clone();
        for (file, css) in &mut next.sheets {
            if next.paired_documents.insert(file.clone()) {
                crate::output::append_scheme(css, scheme);
            }
        }
        Ok(Some(next))
    }
}

/// A host's launched design and source and the edits it has accepted; no file writes.
#[cfg_attr(test, derive(Clone))]
pub struct Design {
    app: PathBuf,
    design_path: Option<PathBuf>,
    fragment: Option<String>,
    selection: bool,
    launched: (String, String),
    current: String,
    source: String,
    imported: Arc<BTreeMap<PathBuf, String>>,
    launched_imported: Arc<BTreeMap<PathBuf, String>>,
    shape: Option<Arc<Shape>>,
    launched_shape: Option<Arc<Shape>>,
    revision: Arc<()>,
    assets: Option<Arc<crate::assets::Cache>>,
    paint: Option<Arc<crate::paint_edit::Publication>>,
    launched_paint: Option<Arc<crate::paint_edit::Publication>>,
    #[cfg(test)]
    seed: crate::paint_edit::Seed,
}

#[cfg(test)]
#[path = "../tests/paint_edits/corpus.rs"]
mod corpus;

/// The checked source and its development publication, held until the page accepts it.
pub struct SourceEdit {
    pub table: serde_json::Value,
    source: String,
    imported: Arc<BTreeMap<PathBuf, String>>,
    shape: Option<Arc<Shape>>,
    assets: Option<Arc<crate::assets::Cache>>,
    paint: crate::paint_edit::Update,
    base: Arc<()>,
    #[cfg(test)]
    fallback: Option<&'static str>,
}
/// The checked token edit, with the publication held until the page accepts it.
pub struct TokenEdit {
    pub table: serde_json::Value,
    pub design: String,
    reopen: bool,
    shape: Option<Arc<Shape>>,
    assets: Option<Arc<crate::assets::Cache>>,
    paint: crate::paint_edit::Update,
    base: Arc<()>,
    #[cfg(test)]
    fallback: Option<&'static str>,
}

impl TokenEdit {
    pub fn design(&self) -> &str {
        &self.design
    }

    pub fn requires_reopen(&self) -> bool {
        self.reopen
    }
}

impl Design {
    pub fn read(app: &Path) -> Result<Self, String> {
        let app = app.canonicalize().map_err(|error| error.to_string())?;
        let entry = app.join("app.contract");
        let imported: Arc<BTreeMap<_, _>> = Arc::new(
            contract::source_graph(&entry)
                .sources
                .into_iter()
                .map(|source| source.path)
                .filter(|path| {
                    *path != entry
                        && path.starts_with(&app)
                        && path.extension().is_some_and(|ext| ext == "contract")
                })
                .map(|path| std::fs::read_to_string(&path).map(|text| (path, text)))
                .collect::<Result<_, _>>()
                .map_err(|error| format!("Read an imported source: {error}"))?,
        );
        let design_path = contract::design_path(&entry);
        let current = design_path
            .as_deref()
            .map(std::fs::read_to_string)
            .transpose()
            .map_err(|e| {
                format!("Could not read the launched design ({e}). Restore the design selected by the app.")
            })?
            .unwrap_or_default();
        let source = std::fs::read_to_string(app.join("app.contract"))
            .map_err(|e| format!("Read the launched source: {e}; restore app.contract"))?;
        Ok(Self::from_sources(
            app,
            source,
            design_path,
            current,
            imported,
        ))
    }

    fn from_sources(
        app: PathBuf,
        source: String,
        design_path: Option<PathBuf>,
        current: String,
        imported: Arc<BTreeMap<PathBuf, String>>,
    ) -> Self {
        Self {
            app,
            design_path,
            fragment: None,
            selection: false,
            launched: (current.clone(), source.clone()),
            current,
            source,
            launched_imported: imported.clone(),
            imported,
            shape: None,
            launched_shape: None,
            revision: Arc::new(()),
            assets: None,
            paint: None,
            launched_paint: None,
            #[cfg(test)]
            seed: Default::default(),
        }
    }
    /// Recompile the source and design from the last launch in an isolated publication.
    pub fn launch_copy(&self) -> Self {
        Self {
            fragment: self.fragment.clone(),
            selection: self.selection,
            assets: self.assets.clone(),
            ..Self::from_sources(
                self.app.clone(),
                self.launched.1.clone(),
                self.design_path.clone(),
                self.launched.0.clone(),
                self.launched_imported.clone(),
            )
        }
    }

    /// Rebuild a refused document from the edits this session accepted.
    pub fn accepted_copy(&self) -> Self {
        Self {
            fragment: self.fragment.clone(),
            selection: self.selection,
            assets: self.assets.clone(),
            ..Self::from_sources(
                self.app.clone(),
                self.source.clone(),
                self.design_path.clone(),
                self.current.clone(),
                self.imported.clone(),
            )
        }
    }

    /// Prepare a fresh page with the token edit's checked inputs.
    pub fn replacement(&self, checked: &TokenEdit) -> Result<Self, String> {
        if !checked.reopen || !Arc::ptr_eq(&checked.base, &self.revision) {
            return Err(
                "The replacement needs the current checked token edit; prepare it again".into(),
            );
        }
        Ok(Self {
            fragment: self.fragment.clone(),
            selection: self.selection,
            assets: checked.assets.clone(),
            ..Self::from_sources(
                self.app.clone(),
                self.source.clone(),
                self.design_path.clone(),
                checked.design.clone(),
                self.imported.clone(),
            )
        })
    }
    /// The resident browser's development publication admits session selection.
    pub fn read_session(
        app: PathBuf,
        source: String,
        design_path: Option<PathBuf>,
        design: String,
        imported: BTreeMap<PathBuf, String>,
    ) -> Self {
        Self {
            selection: true,
            ..Self::from_sources(app, source, design_path, design, Arc::new(imported))
        }
    }
    /// Read the design of a fragment published into this mount id.
    pub fn read_fragment(app: &Path, mount: &str) -> Result<Self, String> {
        Ok(Self {
            fragment: Some(mount.into()),
            ..Self::read(app)?
        })
    }
    /// Publish the development page from the files this session opened.
    pub fn publish(&mut self, out: &Path) -> exact_op::Envelope {
        let mut census = crate::census::Census::design();
        census.edit_only = false;
        census.asset_cache.clone_from(&self.assets);
        census.session_selection = self.selection;
        census.paint = Some(crate::paint_edit::Preparation {
            install_ranges: true,
            ..Default::default()
        });
        census.compile_session = Some(edit_session(
            &self.app,
            self.design_path.as_deref(),
            &self.current,
            &self.source,
            &self.imported,
        ));
        let result = crate::build_for(
            &crate::Build {
                app: self.app.clone(),
                out: out.into(),
                development: true,
                fragment: self.fragment.clone(),
            },
            None,
            crate::ColdEntries::Automatic,
            crate::drawing::Transport::Worker,
            crate::Measure::ExactBrotli,
            &mut census,
        );
        if result.exit_code == 0 {
            self.assets = census.asset_cache.take();
            self.launched.0.clone_from(&self.current);
            self.launched.1.clone_from(&self.source);
            self.launched_imported.clone_from(&self.imported);
            self.shape = Some(Arc::new(take_shape(&mut census)));
            self.launched_shape.clone_from(&self.shape);
            if let Some(paint) = census.paint.take() {
                paint.finish(&census.sites).apply(&mut self.paint);
            }
            self.launched_paint.clone_from(&self.paint);
            self.make_current_paint_exclusive();
            self.revision = Arc::new(());
        }
        result
    }
    pub fn prepare(&self, name: &str, value: &str) -> Result<(String, serde_json::Value), String> {
        self.check_imports()?;
        self.prepare_token_edit(name, value)
            .map(|edit| (edit.design, edit.table))
    }
    pub fn prepare_token_edit(&self, name: &str, value: &str) -> Result<TokenEdit, String> {
        self.prepare_ranged_token_edit(name, value, None)
    }
    pub fn prepare_ranged_token_edit(
        &self,
        name: &str,
        value: &str,
        range: Option<&exact_session_host::DialRange>,
    ) -> Result<TokenEdit, String> {
        edit_tokens(self, name, value, range)
    }
    /// Adopt the checked token after the document has taken its table.
    ///
    /// ```compile_fail
    /// use exact_static_web::Design;
    /// fn bypass_revision(design: &mut Design, text: String) {
    ///     design.accept(Some(text)).unwrap();
    /// }
    /// ```
    pub fn accept_token_edit(&mut self, checked: TokenEdit) -> Result<(), String> {
        if checked.reopen {
            return Err("This checked token edit requires opening its replacement".into());
        }
        self.advance(&checked.base)?;
        self.assets = checked.assets;
        self.current = checked.design;
        if let Some(shape) = checked.shape {
            self.shape = Some(shape);
        }
        checked.paint.apply(&mut self.paint);
        Ok(())
    }
    /// The design selected when the running page was built.
    pub fn selected_design(&self) -> Option<(&Path, &str)> {
        Some((self.design_path.as_deref()?, &self.current))
    }

    /// The source the running page was built from.
    pub fn source(&self) -> &str {
        &self.source
    }
    /// The directory and source preimages held by this publication.
    pub fn app(&self) -> &Path {
        &self.app
    }
    pub fn source_at(&self, path: &Path) -> Option<&str> {
        if path == self.app.join("app.contract") {
            return Some(&self.source);
        }
        self.imported.get(path).map(String::as_str)
    }
    pub fn source_overlays(&self) -> Vec<(PathBuf, String)> {
        overlays(&self.app, &self.source, &self.imported)
    }
    pub fn check_imports(&self) -> Result<(), String> {
        for (path, before) in self.imported.iter() {
            if std::fs::read(path).ok().as_deref() != Some(before.as_bytes()) {
                let name = path.strip_prefix(&self.app).unwrap_or(path);
                return Err(format!(
                    "{} changed since the page was published; reopen it before editing",
                    name.display()
                ));
            }
        }
        Ok(())
    }
    /// The development styles and sites of the page built from `edited`, refused unless its
    /// scripts, which render the live page, differ from the running page's only in those
    /// tables, so applying them in place leaves it as a rebuilt page would be.
    pub fn prepare_source(&self, edited: &str) -> Result<serde_json::Value, String> {
        self.prepare_source_edit(edited.to_owned())
            .map(|edit| edit.table)
    }
    pub fn prepare_source_edit(&self, edited: String) -> Result<SourceEdit, String> {
        self.check_imports()?;
        self.prepare_checked_source_edit(edited, None)
    }
    pub fn prepare_checked_source_edit(
        &self,
        edited: String,
        checked: Option<&exact_session_host::CompiledStyle>,
    ) -> Result<SourceEdit, String> {
        let mut imported = self.imported.clone();
        let mut edited = edited;
        if let Some(checked) =
            checked.filter(|checked| checked.path != self.app.join("app.contract"))
        {
            let before = Arc::make_mut(&mut imported)
                .get_mut(&checked.path)
                .ok_or("The selected source is outside the published app; reopen the page")?;
            *before = std::mem::replace(&mut edited, self.source.clone());
        }
        let checked_plan = checked.map(|checked| {
            checked
                .plan::<(exact_plan::Plan, contract::SourceMap)>()
                .expect("compiled contract plan")
        });
        if let Some((_, map)) = checked_plan {
            for (path, text) in map.compiled_sources() {
                let expected = if path == self.app.join("app.contract") {
                    Some(edited.as_str())
                } else if Some(path) == self.design_path.as_deref() {
                    Some(self.current.as_str())
                } else {
                    imported.get(path).map(String::as_str)
                };
                if expected.is_some_and(|expected| expected != text) {
                    let name = path.strip_prefix(&self.app).unwrap_or(path);
                    return Err(format!(
                        "{} changed during preparation; reopen the page before editing",
                        name.display()
                    ));
                }
            }
        }
        let (mut candidate, hash) = rebuilt(self, &edited, &imported, true, checked_plan)?;
        let paint = candidate.paint.take().expect("source edit preparation");
        #[cfg(test)]
        let fallback = paint.fallback;
        if let Some(delta) = &paint.delta {
            return Ok(SourceEdit {
                table: serde_json::json!({"styles":delta.styles,"sites":delta.shift,"inputs_sha256":hash}),
                source: edited,
                imported,
                shape: None,
                assets: candidate.asset_cache.take(),
                paint: paint.finish(&[]),
                base: self.revision.clone(),
                #[cfg(test)]
                fallback,
            });
        }
        let shape = take_shape(&mut candidate);
        let original = self.baseline()?;
        let comparing = crate::edit_timing::start();
        let same = original.same_scripts(&shape);
        if comparing.is_some() {
            let (routes, bytes, stored) = shape.scripts.work();
            crate::edit_timing::finish(
                comparing,
                "compare script parts and viewport policy",
                serde_json::json!({"routes":routes,"bytes":bytes,"stored":stored}),
            );
        }
        let scheme_changed = original.paired_documents != shape.paired_documents;
        let sheet = original.sheet_change(&shape)?;
        if scheme_changed && sheet.is_none() {
            return Err("This box-shadow changes the document color scheme. Author the paired shadow in Contract and reopen.".into());
        }
        if !same {
            return Err("The edited page differs beyond its styles, so it cannot be kept in place; reopen the page on the edited source".into());
        }
        let mut table = serde_json::json!({"styles":candidate.styles,"sites":candidate.sites,"inputs_sha256":hash});
        if let Some(sheet) = &sheet {
            table["edit_css"] = serde_json::json!(sheet);
        }
        Ok(SourceEdit {
            table,
            source: edited,
            imported,
            shape: Some(Arc::new(shape.installed())),
            assets: candidate.asset_cache.take(),
            paint: paint.finish(&candidate.sites),
            base: self.revision.clone(),
            #[cfg(test)]
            fallback,
        })
    }
    pub fn accept_source(&mut self, checked: SourceEdit) -> Result<(), String> {
        self.advance(&checked.base)?;
        self.assets = checked.assets;
        self.source = checked.source;
        self.imported = checked.imported;
        if let Some(shape) = checked.shape {
            self.shape = Some(shape);
        }
        checked.paint.apply(&mut self.paint);
        Ok(())
    }

    fn advance(&mut self, base: &Arc<()>) -> Result<(), String> {
        if !Arc::ptr_eq(base, &self.revision) {
            return Err(
                "The prepared edit belongs to an older page revision; prepare it again".into(),
            );
        }
        self.revision = Arc::new(());
        Ok(())
    }

    fn baseline(&self) -> Result<Arc<Shape>, String> {
        if let Some(shape) = &self.shape {
            return Ok(shape.clone());
        }
        let (mut original, _) = rebuilt(self, &self.source, &self.imported, false, None)?;
        Ok(Arc::new(take_shape(&mut original)))
    }
    pub fn reset(&mut self) {
        (self.current, self.source) = self.launched.clone();
        self.imported.clone_from(&self.launched_imported);
        self.shape.clone_from(&self.launched_shape);
        self.paint.clone_from(&self.launched_paint);
        self.make_current_paint_exclusive();
        self.revision = Arc::new(());
    }

    fn make_current_paint_exclusive(&mut self) {
        // Relaunch keeps the original publication. Accepted edits replace only their own records.
        if let Some(paint) = &mut self.paint {
            Arc::make_mut(paint);
        }
    }
}

fn prepare_design(
    host: &Design,
    design: &str,
    source: &str,
    imported: &BTreeMap<PathBuf, String>,
    census: &mut crate::census::Census,
    checked: Option<&crate::Compiled>,
) -> Result<crate::Prepared, Vec<exact_diag::Diagnostic>> {
    if let Some(installed) = &host.shape {
        census.edit_scripts = Some(installed.scripts.against());
    }
    census.asset_cache.clone_from(&host.assets);
    census.session_selection = host.selection;
    census.keep_omitted_style_reader = host
        .shape
        .as_ref()
        .is_some_and(|shape| shape.has_omitted_styles);
    let build = crate::Build {
        app: host.app.clone(),
        out: Default::default(),
        development: true,
        fragment: host.fragment.clone(),
    };
    census.compile_session = Some(edit_session(
        &host.app,
        host.design_path.as_deref(),
        design,
        source,
        imported,
    ));
    crate::prepare_checked(&build, census, checked)
}

fn overlays(
    app: &Path,
    source: &str,
    imported: &BTreeMap<PathBuf, String>,
) -> Vec<(PathBuf, String)> {
    std::iter::once((app.join("app.contract"), source.into()))
        .chain(
            imported
                .iter()
                .map(|(path, text)| (path.clone(), text.clone())),
        )
        .collect()
}

fn edit_session(
    app: &Path,
    design_path: Option<&Path>,
    design: &str,
    source: &str,
    imported: &BTreeMap<PathBuf, String>,
) -> contract::CompileSession {
    let mut session = contract::CompileSession::new();
    session.set_contract_overlays(overlays(app, source, imported));
    if let Some(path) = design_path {
        session.set_design_overlay(Some((path.to_path_buf(), design.into())));
    }
    session
}

fn range_shift(before: &str, after: &str, token: bool) -> Option<crate::paint_ranges::Shift> {
    let timing = crate::edit_timing::start();
    let shift = crate::paint_ranges::Shift::literal(before, after, token);
    if timing.is_some() && shift.is_some() {
        crate::edit_timing::finish(
            timing,
            "shift development ranges",
            serde_json::json!({"shifts":1,"sites":0}),
        );
    }
    shift
}

fn literal_token(design: &str, name: &exact_forma::At<String>, next: &str) -> Option<()> {
    let parsed = exact_forma::parse(design).ok()?;
    let token = parsed.tokens.iter().find(|token| token.name == *name)?;
    let color = |text| exact_kernel_style::Color::parse(text).is_some();
    let shadow = |text| exact_kernel_style::style::BoxShadows::check(text).is_ok();
    let before = token.value.value.as_str();
    (color(before) && color(next) || shadow(before) && shadow(next)).then_some(())
}

/// Prepare the live view with its editable tables held apart from its scripts.
fn rebuilt(
    design: &Design,
    source: &str,
    imported: &BTreeMap<PathBuf, String>,
    candidate: bool,
    checked: Option<&crate::Compiled>,
) -> Result<(crate::census::Census, String), String> {
    let mut census = crate::census::Census::design();
    census.paint = Some(crate::paint_edit::Preparation {
        install_ranges: design.launched_shape.is_some(),
        current: design.paint.clone(),
        shift: (candidate && design.paint.is_some())
            .then(|| range_shift(&design.source, source, false))
            .flatten(),
        #[cfg(test)]
        seed: design.seed,
        ..Default::default()
    });
    let prepared = prepare_design(
        design,
        &design.current,
        source,
        imported,
        &mut census,
        checked,
    )
    .map_err(|e| {
        format!(
            "{}; repair the source before editing",
            e.iter()
                .map(|d| d.message.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    Ok((census, prepared.inputs_sha256))
}

fn take_shape(census: &mut crate::census::Census) -> Shape {
    Shape {
        shadow: Arc::new(census.shadow_edit.take().expect("edit shadow census")),
        paired_documents: std::mem::take(&mut census.paired_documents),
        sheets: std::mem::take(&mut census.edit_sheets),
        mode_css: std::mem::take(&mut census.edit_mode_css),
        scripts: census.edit_scripts.take().expect("edit script census"),
        environment: std::mem::take(&mut census.edit_environment),
        has_omitted_styles: census.uses_omitted_style_reader(),
    }
}

/// Check against the host's design, then rebuild the development styles without writing
/// the session's file. The same constant-style lowering prints the publication's table.
fn edit_tokens(
    design: &Design,
    name: &str,
    value: &str,
    range: Option<&exact_session_host::DialRange>,
) -> Result<TokenEdit, String> {
    let app = design.app();
    let entry = app.join("app.contract");
    let (path, before) = design.selected_design().ok_or(
        "The page has no selected design. Add app.forma or select a design in app.json and reopen.",
    )?;
    if contract::design_path(&entry).as_deref() != Some(path) {
        return Err("The page's selected design changed. Reopen it before editing.".into());
    }
    let source = design.source.as_str();
    let mut session = contract::CompileSession::new();
    session.set_contract_overlays(design.source_overlays());
    session.set_design_overlay(Some((path.to_path_buf(), before.into())));
    let params = session.params_of(&entry);
    if params.failed {
        return Err("The launched app did not load; repair its source before editing".into());
    }
    let vocab = contract_lower::forma_vocab();
    let refused = |errors: Vec<exact_forma::Diagnostic>| {
        errors
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let names = exact_forma::EditNames::parse(before, &vocab).map_err(refused)?;
    let target = names.resolve(name).map_err(refused)?;
    let authored = &target.name;
    let parsed_dial = target
        .is_dial()
        .then(|| exact_forma::parse(before))
        .transpose()
        .map_err(refused)?;
    let dial = parsed_dial
        .as_ref()
        .and_then(|design| design.dials.iter().find(|dial| dial.name == *authored));
    let (op, ranged) = match range {
        Some(range) => (
            exact_forma::Op::SetDial {
                name: authored.value.clone(),
                value: value.into(),
            },
            Some(with_dial_range(
                before,
                &authored.value,
                dial,
                value,
                range,
            )?),
        ),
        None => (target.set(value).map_err(refused)?, None),
    };
    let edit = exact_forma::apply_all_with(
        ranged.as_deref().unwrap_or(before),
        &[op],
        &vocab,
        &params.folds(&path.to_string_lossy()),
    )
    .map_err(|e| format!("{name}: {e:?}; use a known token and its declared kind"))?;
    let author_color = dial
        .is_some_and(|d| d.kind == exact_forma::DialKind::Color && d.value.value == "inherit")
        && crate::paint_edit::literal_color(value);
    let mut census = crate::census::Census::design();
    census.paint = Some(crate::paint_edit::Preparation {
        install_ranges: design.launched_shape.is_some(),
        current: design.paint.clone(),
        token: true,
        author_color: author_color.then(|| authored.value.clone()),
        shift: design.paint.as_ref().and_then(|_| {
            if path == app.join("app.forma")
                && (author_color
                    || (!target.is_dial()
                        && literal_token(before, authored, value.trim()).is_some()))
            {
                range_shift(before, &edit.text, true)
            } else {
                None
            }
        }),
        #[cfg(test)]
        seed: design.seed,
        ..Default::default()
    });
    let prepared = prepare_design(
        design,
        &edit.text,
        source,
        &design.imported,
        &mut census,
        None,
    )
    .map_err(|e| {
        format!(
            "{name}: {}; repair the design before editing",
            e.iter()
                .map(|d| d.message.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let paint = census.paint.take().expect("token edit preparation");
    #[cfg(test)]
    let fallback = paint.fallback;
    if let Some(delta) = &paint.delta {
        let mut table = serde_json::json!({"styles":delta.styles,"sites":delta.shift,"inputs_sha256":prepared.inputs_sha256});
        if !delta.dial_sites.is_empty() {
            table["dial_sites"] = serde_json::json!(delta.dial_sites);
        }
        let shape = if delta.paired_color {
            let original = design.baseline()?;
            let paired = original.pair_color(census.edit_scheme)?;
            if let Some(shape) = &paired {
                table["edit_css"] = serde_json::json!(original.sheet_change(shape)?);
            }
            paired.map(Arc::new)
        } else {
            None
        };
        return Ok(TokenEdit {
            table,
            design: edit.text,
            reopen: false,
            assets: census.asset_cache.take(),
            shape,
            paint: paint.finish(&[]),
            base: design.revision.clone(),
            #[cfg(test)]
            fallback,
        });
    }
    let original = design
        .baseline()
        .map_err(|_| format!("{name}: rebuild the launched page before editing tokens"))?;
    let edited = take_shape(&mut census);
    if original.environment != edited.environment {
        return Err(format!(
            "{name}: publication inputs changed; reopen the page before editing tokens"
        ));
    }
    if original.mode_css != edited.mode_css {
        return Err(format!(
            "{name}: editing this token changes a live mode rule; rebuild the page"
        ));
    }
    if original.has_omitted_styles != edited.has_omitted_styles {
        return Err(format!(
            "{name}: editing this token changes omitted style readers. Change the design and reopen the page."
        ));
    }
    if edited.shadow.used {
        if original.paired_documents != edited.paired_documents {
            return Err(format!(
                "{name}: editing this token changes the document scheme for a paired box-shadow; rebuild the page"
            ));
        }
        if original.shadow.alternatives != edited.shadow.alternatives {
            return Err(format!(
                "{name}: editing this token changes a live box-shadow; rebuild the page"
            ));
        }
    }
    let reopen = !original.same_scripts(&edited);
    if reopen && target.is_dial() {
        return Err(format!(
            "`{name}` changes the running page beyond its style table. Author the dial in the selected design and reopen the page."
        ));
    }
    let sheet = if reopen {
        None
    } else {
        original.sheet_change(&edited)?
    };
    let mut table = serde_json::json!({"styles":census.styles,"sites":census.sites,"inputs_sha256":prepared.inputs_sha256});
    let shape = if let Some(sheet) = sheet {
        table["edit_css"] = serde_json::json!(sheet);
        Some(Arc::new(edited.installed()))
    } else {
        None
    };
    let paint = if reopen {
        crate::paint_edit::Update::Replace(None)
    } else {
        paint.finish(&census.sites)
    };
    Ok(TokenEdit {
        table,
        design: edit.text,
        reopen,
        assets: census.asset_cache.take(),
        shape,
        paint,
        base: design.revision.clone(),
        #[cfg(test)]
        fallback,
    })
}

// The ordinary Forma writer checks the resulting value and range together.
fn with_dial_range(
    source: &str,
    name: &str,
    dial: Option<&exact_forma::Dial>,
    value: &str,
    range: &exact_session_host::DialRange,
) -> Result<String, String> {
    use exact_forma::DialKind;
    let dial = dial
        .filter(|d| d.kind != DialKind::Color)
        .ok_or_else(|| format!("`{name}`: --in is for a numeric dial; omit the range"))?;
    let number = |text: &str| {
        let text = text.trim();
        let parse = |literal: &str| literal.parse::<f64>().ok().filter(|n| n.is_finite());
        match dial.kind {
            DialKind::Length => match text.strip_suffix("px") {
                Some(px) => parse(px),
                None => parse(text).filter(|n| *n == 0.0),
            },
            _ => parse(text),
        }
    };
    let bounds = |lo: &str, hi: &str| Some((number(lo)?, number(hi)?));
    let (low, high) = range
        .bounds
        .split_once("..")
        .map(|(lo, hi)| (lo.trim(), hi.trim()))
        .ok_or_else(|| format!("`{name}`: use --in low..high"))?;
    let limits = bounds(low, high)
        .filter(|(lo, hi)| lo <= hi)
        .ok_or_else(|| {
            format!(
                "`{name}`: supply a closed range of {} values, low first",
                dial.kind.name()
            )
        })?;
    let old_step = dial
        .meta
        .iter()
        .find_map(|(key, step)| (key == "step").then_some(step.as_str()));
    let step = range.step.as_deref().map(str::trim);
    if step.is_some_and(|s| number(s).is_none_or(|n| n <= 0.0)) {
        return Err(format!(
            "`{name}`: supply a positive {} step",
            dial.kind.name()
        ));
    }
    if let Some((lo, hi)) = &dial.range {
        if bounds(lo, hi) != Some(limits)
            || step.is_some_and(|s| old_step.and_then(number) != number(s))
        {
            return Err(format!(
                "`{name}`: the supplied range or step differs from the declared range; keep its bounds and step"
            ));
        }
        return Ok(source.into());
    }
    if value.trim() == "inherit" {
        return Err(format!("`{name}`: supply an authored value with --in"));
    }
    if old_step.is_some() && step.is_some_and(|s| old_step.and_then(number) != number(s)) {
        return Err(format!("`{name}`: keep the declared step"));
    }
    let at = source
        .split_inclusive('\n')
        .take(dial.value.line as usize - 1)
        .map(str::len)
        .sum::<usize>()
        + dial.value.col as usize
        - 1;
    let end = at + dial.value.value.len();
    if source.get(at..end) != Some(dial.value.value.as_str()) {
        return Err(format!(
            "`{name}`: the declaration moved; reopen before editing"
        ));
    }
    let mut draft = source.to_owned();
    let step = step
        .filter(|_| old_step.is_none())
        .map(|step| format!(" step={step}"))
        .unwrap_or_default();
    draft.insert_str(end, &format!(" in {low}..{high}{step}"));
    Ok(draft)
}

#[cfg(test)]
#[test]
fn seeded_address_ranges_follow_live_edit_sources() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let old = "component App\n  view\n    text \"Ready\"\n";
    let edited = r#"routes nav
  home "/"
    item "/items/:id"
component App
  state draft = ""
  action edit(value: string)
    draft = value
    nav = push(nav, path("item", value))
  view
    column
      text top(nav).url
      input type="password" value=draft input=edit aria-label="Credential"
"#;
    std::fs::write(
        app.join("app.json"),
        include_str!("../tests/routes/history-app.json"),
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), old).unwrap();

    let host = Design::read(&app).unwrap();
    let entry = host.app.join("app.contract");
    let checked = contract::compile_path_source_mapped(&entry, edited).unwrap();
    for checked in [None, Some(&checked)] {
        let errors = prepare_design(
            &host,
            &host.current,
            edited,
            &host.imported,
            &mut crate::census::Census::default(),
            checked,
        )
        .err()
        .expect("the edit must refuse publication");
        assert_eq!(errors.len(), 1, "{errors:?}");
        let error = &errors[0];
        assert_eq!(error.id, "web.credential-in-address");
        for (range, text) in [
            (
                error.range.as_ref().unwrap(),
                r#"nav = push(nav, path("item", value))"#,
            ),
            (
                &error.related[0].range,
                r#"input type="password" value=draft input=edit aria-label="Credential""#,
            ),
        ] {
            assert_eq!(range.file, "app/app.contract");
            assert!(range.start > old.len(), "{range:?}");
            assert_eq!(&edited[range.start..range.end], text);
        }
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), old);
    }
}
