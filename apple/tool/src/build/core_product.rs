//! Select a catalogue session or compile the links for a dedicated product (LLP 1190 C8).
use super::*;

const FIX: [&str; 7] = [
    "cargo",
    "run",
    "-p",
    "exact-apple-tool",
    "--",
    "build",
    "device",
];

/// A product with a session archive of its own: Hello on the incremental core, the same
/// build with the current engine in the core's place, or the stampable `dev-device` host
/// linked against `exact_core_link::dynamic(StyleColumn::Web)` (LLP 1242 D2.2).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Own {
    Core,
    Seed,
    Tier2,
    DynamicCore,
}

impl Own {
    /// What names the product apart from the default one: its directory and identifier,
    /// and the build option that asks for it.
    fn suffix(self, observed: bool) -> &'static str {
        match (self, observed) {
            (Self::Core, false) => "-core",
            (Self::Seed, false) => "-core-seed",
            (Self::Tier2, false) => "-tier2",
            (Self::DynamicCore, _) => "-dev-device",
            (Self::Core, true) => "-core-observed",
            (Self::Seed, true) => "-core-seed-observed",
            (Self::Tier2, true) => "-tier2-observed",
        }
    }
}

/// What a build holds of a product with a session archive of its own: which of the pair
/// it is, if either, whether it reports the host's launch mark on a device, and the core
/// links generated for its plan.
#[derive(Default)]
pub(super) struct Selected {
    pub(super) module_host: bool,
    pub(super) packages: super::native_views::local::Packages,
    development: bool,
    text_root: bool,
    own: Option<Own>,
    observed: bool,
    stress_lab: bool,
    images: bool,
    worlds: bool,
    gestures: bool,
    ibex_carrier: bool,
    worker_haptics: bool,
    pub(super) clipboard_writer: bool,
    /// The manifest declares `background_tasks`: the app links `ExactBackgroundAdapter` and
    /// `apple/background/BackgroundHost.swift` (`LLP 1266.003`).
    pub(super) background_tasks: bool,
    /// The plan binds `wakelock`: the archive compiles its holders (`exact_wakelock`) and
    /// the app links `Wakelock.swift`.
    pub(super) wakelock: bool,
    pub(super) orientationlock: bool,
    pub(super) audio: bool,
    pub(super) bar_menus: bool,
    pub(super) arrangement: bool,
    pub(super) key_routes: bool,
    pub(super) file_picker: bool,
    pub(super) bound_path: bool,
    pub(super) date_picker: bool,
    select_control: bool,
    switch_control: bool,
    wall_clock: bool,
    pub(super) button_metrics: bool,
    root_settings: bool,
    links: Option<String>,
}

impl Options {
    pub(super) fn release(simulator: bool) -> Self {
        Self {
            simulator,
            development: false,
            reference: false,
        }
    }
}

fn product_for(
    options: Options,
    app: &str,
    source: &Path,
    own: Own,
    observed: bool,
) -> Result<Product> {
    // The reference app links no engine: a build of it under this product's name would
    // be measured as a product it is not.
    if options.reference {
        let named = &own.suffix(false)[1..];
        return Err(Failure::usage(
            exact_diag::ids::CLI_UNEXPECTED_ARGUMENT,
            format!(
                "reference builds the engine-free reference app, which has no engine for {named} to choose; name reference or {named}, not both"
            ),
        ));
    }
    let action = if observed {
        BuildAction::LinkObserved(own)
    } else {
        BuildAction::LinkOwn(own)
    };
    options.link_standalone(app, source, action)
}

fn hello(options: Options, own: Own, observed: bool) -> Result<Product> {
    let source = root().join("apps/hello/app.contract");
    product_for(options, "hello", &source, own, observed)
}

/// Build hello on the incremental core (LLP 1190 C8): a second, explicit build beside the
/// default one on the current engine, under its own product name and identifier.
pub fn build_core(options: Options) -> Result<Product> {
    hello(options, Own::Core, false)
}

/// The core product's build with the current engine in the core's place: the pair its
/// bytes and launch are read against, and the link the forbidden-object gate must refuse.
#[doc(hidden)]
pub fn build_core_seed(options: Options) -> Result<Product> {
    hello(options, Own::Seed, false)
}

/// Build the Tier-2 inline text vertical slice (`apps/tier2-text/app.contract`, `LLP 1186.003` D4):
/// `exact-text` + session-local `CoreTextShaper` + `CTFontDrawGlyphs` rendering.
pub fn build_tier2(options: Options) -> Result<Product> {
    let source = root().join("apps/tier2-text/app.contract");
    product_for(options, "tier2-text", &source, Own::Tier2, false)
}

/// Build any app whose plan the incremental core admits whole, on the core.
pub fn build_app_core(options: Options, app: &str) -> Result<Product> {
    let source = root().join(format!("apps/{app}/app.contract"));
    build_app_core_from(options, app, &source)
}

/// Build any app source whose plan the incremental core admits whole, on the core.
pub fn build_app_core_from(options: Options, app: &str, source: &Path) -> Result<Product> {
    product_for(options, app, source, Own::Core, false)
}

/// Link a standalone Simulator app under the identity declared in its manifest.
pub fn build_simulator_app(app: &str, source: &Path) -> Result<Product> {
    Options::release(true).link_standalone(app, source, BuildAction::LinkSimulatorApp)
}

/// The paired build of any app on the current engine using the core product's own recipe.
#[doc(hidden)]
pub fn build_app_core_seed(options: Options, app: &str) -> Result<Product> {
    let source = root().join(format!("apps/{app}/app.contract"));
    product_for(options, app, &source, Own::Seed, false)
}

/// Build the stampable unsigned physical-device development host (`dev-device`,
/// `PLATFORM_IOS = 2`) on `engine/core` with `StyleColumn::Web`, live clock, and
/// unconditional `URLSession` transport, compiled without `-D RESIDENT` (LLP 1242 D2.2).
pub fn build_dev_device() -> Result<Product> {
    hello(
        Options {
            simulator: false,
            development: true,
            reference: false,
        },
        Own::DynamicCore,
        false,
    )
}

/// The pair linked again for a device with the host's launch mark compiled in, the core
/// first: release products under identifiers of their own, unsigned. The shipping pair
/// links none of it.
pub fn build_observed_pair() -> Result<[Product; 2]> {
    let device = Options::release(false);
    Ok([
        hello(device, Own::Core, true)?,
        hello(device, Own::Seed, true)?,
    ])
}

impl Selected {
    pub(super) fn for_build(action: &BuildAction<'_>, development: bool) -> Self {
        Self {
            development,
            ..Self::of(action)
        }
    }

    pub(super) fn of(action: &BuildAction<'_>) -> Self {
        let (own, observed) = match action {
            BuildAction::ModuleHost(_) => (Some(Own::DynamicCore), false),
            BuildAction::LinkSimulatorApp => (Some(Own::Core), false),
            BuildAction::LinkOwn(own) => (Some(*own), false),
            BuildAction::LinkObserved(own) => (Some(*own), true),
            _ => (None, false),
        };
        Self {
            own,
            module_host: matches!(action, BuildAction::ModuleHost(_)),
            observed,
            stress_lab: own == Some(Own::Tier2),
            ..Self::default()
        }
    }

    /// Whether the product builds on the incremental core.
    pub(super) fn is_core(&self) -> bool {
        self.module_host || matches!(self.own, Some(Own::Core | Own::Tier2))
    }

    /// Whether the product selects the Tier-2 inline text stack (`LLP 1186.003` D4).
    pub(super) fn is_tier2(&self) -> bool {
        self.own == Some(Own::Tier2)
    }

    pub(super) fn select_app_providers(
        &mut self,
        plan: &exact_plan::Plan,
        manifest: &serde_json::Value,
        standalone: bool,
    ) -> std::result::Result<(), String> {
        self.button_metrics = super::button_metrics::sized(plan);
        let per_app = standalone && !matches!(self.own, Some(Own::Seed | Own::DynamicCore));
        self.audio = crate::admit::audio(plan, manifest, per_app)?;
        if self.button_metrics && !per_app {
            return Err(super::button_metrics::UNSUPPORTED.into());
        }
        let local = super::native_views::local::has_calls(plan)
            || super::native_views::local::has_views(plan);
        if local && !standalone {
            return Err("Local Swift providers require a standalone UIKit app".into());
        }
        self.clipboard_writer = super::clipboard::select(plan, manifest, standalone)?;
        self.background_tasks = manifest
            .get("background_tasks")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|entries| !entries.is_empty());
        if self.background_tasks && !per_app {
            return Err(
                "background_tasks require a per-app standalone UIKit product with ExactBackgroundAdapter linked"
                    .into(),
            );
        }
        if let Some((_, message)) = exact_apple_stamp::classify::unlinked_wakelock(plan) {
            if !standalone {
                return Err(message.into());
            }
            self.wakelock = true;
        }
        if let Some((_, message)) = exact_apple_stamp::classify::unlinked_orientationlock(plan) {
            if !per_app {
                return Err(message.into());
            }
            self.orientationlock = true;
        }
        let screen = self.wakelock || self.orientationlock;
        if !self.audio && !local && !self.clipboard_writer && !screen && !self.button_metrics {
            return Ok(());
        }
        match self.own {
            None => self.own = Some(Own::Core),
            Some(Own::Core | Own::Tier2) => {}
            Some(Own::DynamicCore) if self.module_host => {}
            Some(Own::Seed | Own::DynamicCore) => {
                return Err(
                    "Swift providers require a per-app core or Tier-2 UIKit archive".into(),
                );
            }
        }
        Ok(())
    }

    /// Auto-promotes an ordinary or core product to Tier-2 inline text (`LLP 1186.003` D1)
    /// without attaching the demo Stress Lab overlay.
    pub(super) fn promote_tier2(&mut self) -> bool {
        if matches!(self.own, None | Some(Own::Core)) {
            self.own = Some(Own::Tier2);
            return true;
        }
        false
    }

    /// Whether to link the interactive benchmark & Stress Lab overlay (`apps/tier2-text`).
    pub(super) fn has_tier2_stress_lab(&self) -> bool {
        self.is_tier2() && self.stress_lab
    }

    /// Selects `exact_apple_world` on a core product when the app declares `worlds`.
    pub(super) fn set_worlds(&mut self, worlds: bool) {
        self.worlds = worlds;
        if worlds && self.own.is_none() {
            self.own = Some(Own::Core);
        }
    }

    /// Enables the `gestures` Cargo feature on a core/world/tier2 product archive
    /// so `worlds` or `tier2` products that also declare `gesture="..."` never drop
    /// `--cfg exact_apple_world` or `--cfg exact_tier2_text`.
    pub(super) fn set_gestures(&mut self, gestures: bool) {
        self.gestures = gestures;
    }

    /// Enables the `ibex-carrier` Cargo feature on a core/world/tier2 product archive
    /// when `app.ibc` is bundled beside `app.contract` (`LLP 1208`, P9).
    pub(super) fn set_ibex_carrier(&mut self, ibex_carrier: bool) {
        self.ibex_carrier = ibex_carrier;
    }

    /// Whether the product is the pair's second link, which a device build observes.
    pub(super) fn observed(&self) -> bool {
        self.observed
    }

    /// Compiles the launch mark's report into the observed link and `GlyphTextView.swift`
    /// into a Tier-2 product, and into no other.
    pub(super) fn mark(&self, sources: &mut Vec<PathBuf>) {
        if self.observed {
            sources.push(root().join("apple/swift/LaunchMark.swift"));
        }
        if self.is_tier2() {
            sources.push(root().join("apple/selection/GlyphLayout.swift"));
            sources.push(root().join("apple/swift/GlyphTextView.swift"));
            if self.has_tier2_stress_lab() {
                sources.push(root().join("apple/tests/swift/Tier2StressLab.swift"));
            }
        }
    }

    /// Extra Apple frameworks and link-time invariants required by an opt-in product
    /// (`CoreText` for Tier-2 text; `_exact_snapshot_admits_canvas` for Canvas/World).
    pub(super) fn link_frameworks(&self, canvas: bool, has_engine: bool, args: &mut Vec<String>) {
        if self.is_tier2() {
            args.extend(strings(&[
                "-framework",
                "CoreText",
                "-framework",
                "CoreFoundation",
            ]));
        }
        if has_engine && (canvas || self.worlds) {
            args.extend(strings(&[
                "-Xlinker",
                "-u",
                "-Xlinker",
                "_exact_snapshot_admits_canvas",
            ]));
        }
    }

    /// The property list, which names an observed link's product to the mark it reports: a
    /// signed bundle keeps that name under any identifier.
    pub(super) fn named(&self, plist: String) -> String {
        match self.own.filter(|_| self.observed) {
            Some(own) => plist.replace(
                "</dict></plist>",
                &format!(
                    "<key>ExactObserved</key><string>{}</string></dict></plist>",
                    &own.suffix(false)[1..]
                ),
            ),
            None => plist,
        }
    }

    /// Whether the product links a session archive of its own, outside the catalogue.
    pub(super) fn is_some(&self) -> bool {
        self.own.is_some()
    }

    /// Whether the product is the stampable `dev-device` dynamic-core host (LLP 1242 D2.2).
    pub(super) fn is_dynamic_core(&self) -> bool {
        self.own == Some(Own::DynamicCore)
    }

    pub(super) fn is_shared_host(&self) -> bool {
        self.module_host || self.is_dynamic_core()
    }

    pub(super) fn select_text_root(&mut self, plan: &exact_plan::Plan, updates: bool) {
        self.text_root = !self.development
            && !self.packages.selected()
            && !updates
            && exact_core_plan::plain_text_root(plan)
            && !exact_core_plan::needs_data(plan)
            && !plan.uses_components_format()
            && !plan.root_settings_required()
            && plan.theme.is_empty();
    }

    pub(super) fn select_plan_updates(&mut self, updates: bool) {
        if let (true, Some(links)) = (updates, &mut self.links) {
            exact_core_link::enable_plan_updates(links);
        }
    }

    pub(super) fn select_haptic_commands(
        &mut self,
        plan: &exact_plan::Plan,
        hooks: &swift_hooks::SwiftHooks,
    ) -> bool {
        let needed = exact_core_plan::haptic_commands_required(plan)
            || self.is_dynamic_core()
            || hooks.resident
            || hooks.delivery != swift_hooks::DeliveryHooks::None;
        self.worker_haptics = hooks.worker_engine && needed;
        needed
    }

    /// What names the product apart from the default one; nothing for the default.
    pub(super) fn suffix(&self) -> &'static str {
        self.own.map_or("", |own| own.suffix(self.observed))
    }

    /// For a product on the core, the links generated for its plan and its registry in
    /// place of the current engine's: no link registry, since the links are compiled into
    /// the engine, and no routed entries. In the registry's place the host passes null for
    /// a session that opens its root at creation, and a word the session never reads for
    /// one whose first open is the host's. A plan the core does not admit whole is
    /// refused by the keys it lacks. Any other product keeps what it has.
    pub(super) fn register(
        &mut self,
        plan: &exact_plan::Plan,
        map: Option<&contract::SourceMap>,
        router: bool,
        images: bool,
        native_hints: bool,
        scene_admission: bool,
        header: &mut String,
        registry: &mut String,
    ) -> Result<()> {
        self.switch_control = exact_core_plan::needs_switch(plan);
        if !self.text_root && !matches!(self.own, Some(Own::Core | Own::Tier2 | Own::DynamicCore)) {
            return Ok(());
        }
        if matches!(self.own, Some(Own::Core | Own::Tier2)) {
            self.images = images;
            self.select_control = exact_core_link::plan_uses_select(plan);
            self.key_routes = crate::selection::window_keys(plan);
            self.wall_clock = exact_origin_state::time::reads_wall_clock(plan);
            self.root_settings = plan.root_settings_required();
            let mut gaps = Vec::new();
            let development = self.development && self.packages.can_reuse_host();
            self.links = Some(
                exact_core_link::emit_uikit_with_sites(
                    plan,
                    images,
                    self.is_tier2(),
                    native_hints,
                    scene_admission,
                    development,
                    &mut gaps,
                )
                .map_err(|reason| {
                    if let Some(map) = map.filter(|_| !gaps.is_empty()) {
                        let mut findings = Vec::new();
                        for (node, id) in crate::admit::paint_sites(plan, &gaps) {
                            let binding = plan.binding(id);
                            let Some((file, span)) =
                                map.binding_source(node.0 as usize, binding.kind, binding.id)
                            else {
                                continue;
                            };
                            let Some((_, text)) =
                                map.compiled_sources().find(|(path, _)| *path == file)
                            else {
                                continue;
                            };
                            let Some((start, end)) = contract::edits::span_byte_range(text, span)
                            else {
                                continue;
                            };
                            let mut finding =
                                crate::failure::check_failed(&reason, &["exact", "check", "ios"])
                                    .range(exact_diag::Range::in_text(
                                        file.to_string_lossy(),
                                        text,
                                        start,
                                        end,
                                    ));
                            finding.actual = Some("style-binding.computed".into());
                            finding.expected = Some(exact_core_link::UIKIT_PAINT_REPAIR.into());
                            findings.push(finding);
                        }
                        if !findings.is_empty() {
                            return Failure::Admission(findings);
                        }
                    }
                    Failure::finding(
                        format!("the incremental core does not admit this plan whole: {reason}"),
                        &FIX,
                    )
                })?,
            );
        }
        header.clear();
        if self.is_tier2() {
            header.push_str(swift_hooks::TIER2_TEXT_C_HEADER);
            if self.has_tier2_stress_lab() {
                header.push_str(swift_hooks::TIER2_STRESS_LAB_C_HEADER);
            }
        }
        let entries = if router {
            ""
        } else {
            "extension SessionView { func presentEntries() throws {} }\n"
        };
        let image_shims = if images { CORE_IMAGE_SHIMS } else { "" };
        *registry = format!("import UIKit\n{OPENS}\n{entries}{image_shims}");
        if self.text_root {
            registry.push_str(
                "@inline(__always) func fixedTextRoot(_: SessionView) -> Bool { true }\n",
            );
        }
        Ok(())
    }

    pub(super) fn emit_wall_clock(
        &self,
        archive: Option<SessionArchive>,
        worker: bool,
        header: &mut String,
        registry: &mut String,
    ) {
        if self.wall_clock || self.is_dynamic_core() || archive.is_some_and(|a| a.wall_clock) {
            link_wall_clock(header, registry, worker, false);
            *registry += include_str!("../../../swift/WallClock.swift");
        }
    }

    /// Wire `exact_images_sizes` for a core product with images to the session or captured
    /// archive's real `image_sizes` entry instead of a no-op stub (`LLP 1224.000` D2).
    pub(super) fn emit_image_sizes(
        &self,
        images: bool,
        selected_inputs: Option<captured_inputs::CapturedInputs>,
        worker_engine: bool,
        header: &mut String,
        registry: &mut String,
    ) {
        if !images || !matches!(self.own, Some(Own::Core | Own::Tier2 | Own::DynamicCore)) {
            return;
        }
        let symbol = if worker_engine {
            "exact_worker_image_sizes".to_owned()
        } else {
            match selected_inputs {
                Some(selected) => format!("{}image_sizes", selected.prefix()),
                None => "exact_session_image_sizes".to_owned(),
            }
        };
        *header += &format!(
            "bool {symbol}(void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);\n"
        );
        *registry += &format!("let exact_images_sizes = {symbol}\n");
    }

    fn ios_plan(
        &self,
        development: bool,
        (catalogue, target, piece): (&str, &str, &str),
        host_requires_std: bool,
    ) -> CoreArchivePlan {
        CoreArchivePlan {
            target: target.into(),
            deployment_target: None,
            development,
            catalogue: catalogue.into(),
            piece: piece.into(),
            images: self.images,
            worlds: self.worlds,
            tier2: self.is_tier2(),
            gestures: self.gestures,
            tier2_stress_lab: self.has_tier2_stress_lab(),
            literal_colours: false,
            debug_info: false,
            appkit_host: false,
            mac_reader: false,
            mac_markdown: false,
            host_requires_std,
            ibex_carrier: self.ibex_carrier,
            app_modules: self.packages.calls,
            app_module_views: self.packages.local_views(),
            worker_haptics: self.worker_haptics,
            clipboard_writer: self.clipboard_writer,
            wakelock: self.wakelock,
            orientationlock: self.orientationlock,
            audio: self.audio,
            bar_menus: self.bar_menus,
            arrangement: self.arrangement,
            key_routes: self.key_routes,
            file_picker: self.file_picker,
            bound_path: self.bound_path,
            date_picker: self.date_picker,
            select_control: self.select_control,
            switch_control: self.switch_control,
            wall_clock: self.wall_clock,
            button_metrics: self.button_metrics,
            root_settings: self.root_settings,
            mac_store: None,
            mac_store_package: None,
            mac_store_sources: Vec::new(),
        }
    }

    /// The archive the product links: its own session archive, built in its directory, or
    /// for every other product the catalogue's `piece` under `prebuilt`.
    pub(super) fn archive(
        &self,
        out: &Path,
        options: Options,
        prebuilt: &Path,
        (catalogue, target, piece): (&str, &str, &str),
        host_requires_std: bool,
    ) -> Result<PathBuf> {
        match self.own {
            Some(Own::DynamicCore) => {
                dynamic_archive(out, options, (catalogue, piece), self.module_host)
            }
            Some(_) => {
                let plan = self.ios_plan(
                    options.development,
                    (catalogue, target, piece),
                    host_requires_std,
                );
                archive(out, &plan, self.links.as_deref())
            }
            None => {
                // The base transport archive also exports the general session. Without a
                // request entry, dead stripping removes the carrier.
                let piece = if (catalogue, piece) == ("rust", "session") && !self.text_root {
                    "transport"
                } else {
                    piece
                };
                Ok(prebuilt.join(format!(
                    "{catalogue}/{target}/release/libexact_apple_{piece}.a"
                )))
            }
        }
    }
}

/// What a core product's host passes where another product passes its link registry.
const OPENS: &str = "func appLinks(_ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? { openAtCreation ? nil : UnsafeMutableRawPointer(bitPattern: 1) }";

/// Core products with images publish `ImageSource` and `ImageStyle` directly through the
/// primary scene tables, so `ImageHost.swift` reads sources from `exact_snapshot_side_text`
/// without linking the companion image archive.
const CORE_IMAGE_SHIMS: &str = "\
func exact_images_snapshot_source(_ raw: UnsafeRawPointer?, _ id: UInt32, _ count: UnsafeMutablePointer<Int>?) -> UnsafePointer<UInt8>? {
  exact_snapshot_side_text(raw, SceneTable.imagesource.rawValue, UInt64(id), count)
}
";

/// Map a supported core product piece to its Cargo package and library target name.
fn package_for(piece: &str) -> Option<(&'static str, &'static str)> {
    match piece {
        "session" => Some(("exact-apple-session", "exact_apple_session")),
        "transport" => Some(("exact-apple-transport", "exact_apple_transport")),
        "shown" => Some(("exact-apple-shown", "exact_apple_shown")),
        "inputs" => Some(("exact-apple-inputs", "exact_apple_inputs")),
        _ => None,
    }
}

/// Core products support the session, transport, shown, and inputs archives of the
/// base, typography, native, admission, and vector catalogues, in both release and development builds.
fn admit(_development: bool, catalogue: &str, piece: &str) -> Result<(&'static str, &'static str)> {
    let base_catalogue = catalogue.strip_suffix("-images").unwrap_or(catalogue);
    if !matches!(
        base_catalogue,
        "rust"
            | "rust-typography"
            | "rust-native"
            | "rust-admission"
            | "rust-vectors"
            | "rust-vectors-typography"
            | "rust-vectors-native"
            | "rust-vectors-admission"
    ) {
        return Err(Failure::finding(
            format!(
                "a core product's session has no {piece} archive of the {catalogue} catalogue; build this product on the current engine"
            ),
            &FIX,
        ));
    }
    package_for(piece).ok_or_else(|| {
        Failure::finding(
            format!(
                "a core product's session has no {piece} archive of the {catalogue} catalogue; build this product on the current engine"
            ),
            &FIX,
        )
    })
}

/// Bind the wall clock refresh entry to the object that owns this session's engine.
pub fn link_wall_clock(header: &mut String, swift: &mut String, worker: bool, origin: bool) {
    let owner = match (origin, worker) {
        (true, _) => "origin_view",
        (_, true) => "worker",
        _ => "session",
    };
    let entry = format!("exact_{owner}_refresh_wall_clock");
    *header += &format!("bool {entry}(void *);\n");
    *swift += &format!("let refreshSessionWallClock = {entry}\n");
}

/// The directory, under a product's own, that its session archive is built in, and the
/// cfg that selects the core in it. The catalogue shares the cfg for fixed text.
const DIRECTORY: &str = "rust-core";
const DIRECTORY_TIER2: &str = "rust-core-tier2";
const DYNAMIC_DIRECTORY: &str = "rust-core-dynamic";
const SELECTS: &str = "exact_core_product";
const DYNAMIC: &str = "exact_core_dynamic";
const NO_STD: &str = "exact_core_no_std";
const TIER2_TEXT: &str = "exact_tier2_text";

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn recipe(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    tier2: bool,
    links: Option<&str>,
) -> Vec<String> {
    recipe_with_options(
        directory,
        target,
        development,
        catalogue,
        piece,
        images,
        false,
        tier2,
        false,
        false,
        false,
        links,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn recipe_with_options(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    worlds: bool,
    tier2: bool,
    gestures: bool,
    ibex_carrier: bool,
    tier2_stress_lab: bool,
    links: Option<&str>,
) -> Vec<String> {
    let mut selected = Selected::of(&BuildAction::LinkOwn(if tier2 {
        Own::Tier2
    } else {
        Own::Core
    }));
    selected.images = images;
    selected.worlds = worlds;
    selected.gestures = gestures;
    selected.ibex_carrier = ibex_carrier;
    selected.stress_lab = tier2_stress_lab;
    let plan = selected.ios_plan(development, (catalogue, target, piece), false);
    core_archive_recipe(directory, &plan, links).unwrap()
}

fn core_archive_args(directory: &str, target: &str, piece: &str) -> Vec<String> {
    let (package, _) = package_for(piece).expect("admitted core product piece");
    let mut args = rust_archive_in(target, directory, package);
    args.extend(strings(&[
        "--offline",
        "--message-format=json-render-diagnostics",
    ]));
    args
}

fn recipe_for_plan(directory: &str, plan: &CoreArchivePlan, links: Option<&str>) -> Vec<String> {
    let target = &plan.target;
    let catalogue = &plan.catalogue;
    let piece = plan.piece.as_str();
    let mut args = core_archive_args(directory, target, piece);
    let mut features = Vec::new();
    let session_feature = |name: &str| {
        if piece == "session" {
            name.to_owned()
        } else {
            format!("exact-apple-session/{name}")
        }
    };
    if plan.tier2 {
        features.push(session_feature(if plan.tier2_stress_lab {
            "tier2-stress-lab"
        } else {
            "tier2-text"
        }));
    }
    if plan.gestures {
        features.push(session_feature("gestures"));
    }
    if plan.app_modules {
        features.push(session_feature("app-modules"));
    } else if plan.app_module_views {
        features.push(session_feature("app-module-views"));
    }
    if plan.ibex_carrier {
        features.push(session_feature("ibex-carrier"));
    }
    if plan.clipboard_writer {
        features.push(if matches!(piece, "inputs" | "shown") {
            "clipboard-writer".to_owned()
        } else {
            session_feature("clipboard-writer")
        });
    }
    if plan.worker_haptics {
        features.push("worker-haptics".to_owned());
    }
    if !features.is_empty() {
        args.push("--features".into());
        args.push(features.join(","));
    }
    let mut flags: Vec<&str> = Vec::new();
    if links.is_some() {
        flags.extend([
            "--remap-path-prefix=.=exact3",
            "--remap-path-prefix=/rustc/=/rustc/",
        ]);
    }
    catalogue_flags(&mut flags, catalogue, plan.images);
    // AppKit module packs need these callbacks even without a per-plan links file.
    for (enabled, flag) in [
        (plan.worlds, "exact_apple_world"),
        (plan.tier2, TIER2_TEXT),
        (plan.switch_control, "exact_switch_control"),
        (plan.root_settings, "exact_root_settings"),
        (plan.wall_clock, "exact_wall_clock"),
    ] {
        if enabled {
            flags.extend(["--cfg", flag]);
        }
    }
    if let Some(links) = links {
        flags.extend(["--cfg", SELECTS]);
        for (enabled, flag) in [
            (plan.button_metrics, "exact_button_metrics"),
            (plan.select_control, "exact_select_control"),
            (plan.key_routes, "exact_key_routes"),
            (plan.bar_menus, "exact_bar_menus"),
            (plan.arrangement, "exact_arrangement"),
            (plan.file_picker, "exact_file_input"),
            (plan.bound_path, "exact_bound_path"),
            (plan.date_picker, "exact_date_input"),
            (plan.orientationlock, "exact_orientationlock"),
            (plan.audio, "exact_audio"),
            (plan.wakelock, "exact_wakelock"),
            (plan.uses_no_std(), NO_STD),
        ] {
            if enabled {
                flags.extend(["--cfg", flag]);
            }
        }
        args.push("--config".into());
        args.push("profile.release.panic=\"abort\"".into());
        args.push("--config".into());
        args.push(format!("env.EXACT_CORE_LINKS={links:?}"));
    }
    push_rustflags(&mut args, &flags);
    args
}

/// Cargo's arguments for the stampable `dev-device` dynamic-core archive (LLP 1242 D2.2):
/// isolated in `rust-core-dynamic` with `exact_core_dynamic` so per-app core products never
/// depend on `exact-core-link`, `exact-runner`, or `exact-kernel` (P9).
fn dynamic_recipe(
    directory: &str,
    target: &str,
    catalogue: &str,
    piece: &str,
    extra_cfgs: &[&str],
) -> Vec<String> {
    let mut args = core_archive_args(directory, target, piece);
    args.extend(strings(&["--config", "profile.release.panic=\"abort\""]));
    let mut flags = vec![
        "--remap-path-prefix=.=exact3",
        "--remap-path-prefix=/rustc/=/rustc/",
    ];
    for cfg in [
        SELECTS,
        DYNAMIC,
        "exact_bar_menus",
        "exact_arrangement",
        "exact_date_input",
        "exact_wall_clock",
    ] {
        flags.extend(["--cfg", cfg]);
    }
    if catalogue.starts_with("rust-vectors") {
        flags.extend(["--cfg", "exact_bound_path"]);
    }
    if !extra_cfgs.contains(&"exact_host_appkit") {
        flags.extend(["--cfg", "exact_key_routes"]);
        flags.extend(["--cfg", "exact_file_input"]);
        flags.extend(["--cfg", "exact_switch_control"]);
        flags.extend(["--cfg", "exact_select_control"]);
    }
    catalogue_flags(&mut flags, catalogue, catalogue.ends_with("-images"));
    for &cfg in extra_cfgs {
        flags.extend(["--cfg", cfg]);
    }
    push_rustflags(&mut args, &flags);
    args
}

fn dynamic_archive(
    out: &Path,
    options: Options,
    (catalogue, piece): (&str, &str),
    module_host: bool,
) -> Result<PathBuf> {
    let (_, library) = admit(options.development, catalogue, piece)?;
    let dir = out.join(DYNAMIC_DIRECTORY);
    let target = catalogue::target(options.simulator);
    let mut args = dynamic_recipe(archive_path(&dir)?, target, catalogue, piece, &[]);
    if module_host {
        args.extend(strings(&[
            "--features",
            if piece == "session" {
                "app-modules,clipboard-writer"
            } else {
                "exact-apple-session/app-modules,clipboard-writer"
            },
        ]));
    }
    let cargo = catalogue::device_cargo(&root(), &dir, &mut args)?;
    let messages = catalogue::run_recipe_command(&root(), cargo, "cargo", &args)?;
    artifact_archive(&messages, library)
        .ok_or_else(|| Failure::Internal(format!("Cargo reported no {library} archive")))
}

fn core_directory(out: &Path, tier2: bool) -> PathBuf {
    out.join(if tier2 { DIRECTORY_TIER2 } else { DIRECTORY })
}

fn archive_path(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| "the core product's output path is not UTF-8".into())
}

fn core_links(out: &Path, source: &str) -> Result<String> {
    let path = out.join("core-links.rs");
    // Cargo tracks this include! by timestamp. Keep an unchanged archive fresh.
    if fs::read(&path).as_deref().ok() != Some(source.as_bytes()) {
        fs::write(&path, source).map_err(|e| e.to_string())?;
    }
    Ok(archive_path(&path)?.to_owned())
}

#[cfg(test)]
pub(super) fn command(
    out: &Path,
    options: Options,
    selected: (&str, &str),
    product: &Selected,
) -> Result<(std::process::Command, Vec<String>)> {
    let plan = product.ios_plan(
        options.development,
        (selected.0, catalogue::target(options.simulator), selected.1),
        false,
    );
    archive_command(out, &plan, product.links.as_deref())
}

/// Shared single-archive Apple Core-product recipe plan (`LLP 1252` D1.2, `P11`).
#[derive(Clone, Debug)]
pub struct CoreArchivePlan {
    pub target: String,
    pub deployment_target: Option<String>,
    pub development: bool,
    pub catalogue: String,
    pub piece: String,
    pub images: bool,
    pub worlds: bool,
    pub tier2: bool,
    pub gestures: bool,
    pub tier2_stress_lab: bool,
    pub literal_colours: bool,
    /// Emit DWARF line tables inside the release staticlib so macOS `dsymutil` captures Rust
    /// symbols before `strip -S -x` strips the shipping executable (`LLP 1258.002` D3).
    pub debug_info: bool,
    /// Enable `Host::Appkit` snapshot validation in `apple/src/snapshot.rs` (`LLP 1258.001` D1).
    pub appkit_host: bool,
    /// A virtualized AppKit list presents a local WebKit document on the worker.
    pub mac_reader: bool,
    pub mac_markdown: bool,
    /// Swift entry points that need the full session even in the minimal scene catalogue.
    pub host_requires_std: bool,
    pub ibex_carrier: bool,
    pub app_modules: bool,
    pub app_module_views: bool,
    pub worker_haptics: bool,
    pub clipboard_writer: bool,
    pub wakelock: bool,
    pub orientationlock: bool,
    pub audio: bool,
    pub bar_menus: bool,
    pub arrangement: bool,
    pub key_routes: bool,
    pub file_picker: bool,
    pub bound_path: bool,
    pub date_picker: bool,
    pub select_control: bool,
    pub switch_control: bool,
    pub wall_clock: bool,
    pub button_metrics: bool,
    pub root_settings: bool,
    pub mac_store: Option<PathBuf>,
    pub mac_store_package: Option<mac_store::Package>,
    /// Names of app calls routed to the native store.
    pub mac_store_sources: Vec<String>,
}

impl CoreArchivePlan {
    /// The minimal generated session omits styled text, identifier and window entry points.
    /// Swift link selection and the archive's Rust flags must agree on this ABI.
    pub fn uses_no_std(&self) -> bool {
        !self.development
            && !self.host_requires_std
            && !self.root_settings
            && !self.button_metrics
            && !self.images
            && !self.worlds
            && !self.tier2
            && !self.gestures
            && !self.ibex_carrier
            && !self.app_modules
            && !self.clipboard_writer
            && self.mac_store.is_none()
            && self.catalogue == "rust"
            && self.piece == "session"
    }
}

/// Build the exact `cargo rustc` arguments for a single Apple Core-product staticlib
/// archive (`session`, `shown`, `inputs`, or `transport`), shared by iOS and macOS (`P11`).
pub fn core_archive_recipe(
    directory: &str,
    plan: &CoreArchivePlan,
    links_path: Option<&str>,
) -> Result<Vec<String>> {
    admit(plan.development, &plan.catalogue, &plan.piece)?;
    if links_path.is_none() && (plan.audio || plan.wakelock || plan.orientationlock) {
        return Err("Generate per-app links for audio, wakelock or orientationlock.".into());
    }
    let mut args = recipe_for_plan(directory, plan, links_path);
    if plan.debug_info {
        args.push("--config".into());
        args.push("profile.release.debug=\"line-tables-only\"".into());
    }
    let mut extra_cfgs = Vec::new();
    if plan.mac_store.is_some() {
        extra_cfgs.push("exact_mac_store");
    }
    if plan.literal_colours {
        extra_cfgs.push("exact_no_scene_colours");
    }
    if plan.appkit_host {
        extra_cfgs.push("exact_host_appkit");
        if plan.development && links_path.is_none() && (plan.app_modules || plan.app_module_views) {
            extra_cfgs.extend([SELECTS, DYNAMIC]);
        }
        if plan.mac_markdown {
            extra_cfgs.push("exact_mac_markdown");
        }
        if plan.mac_reader {
            extra_cfgs.push("exact_mac_reader");
        }
        if plan.piece == "inputs" && plan.app_modules {
            extra_cfgs.push("exact_mac_modules");
        }
        // The inputs archive accepts owned replies from either Mac provider.
        if plan.piece == "inputs" && (plan.ibex_carrier || plan.mac_store.is_some()) {
            extra_cfgs.push("exact_mac_calls");
        }
    }
    if !extra_cfgs.is_empty() {
        let extra = extra_cfgs
            .iter()
            .map(|c| format!("'--cfg','{c}'"))
            .collect::<Vec<_>>()
            .join(",");
        if let Some(last) = args
            .last_mut()
            .filter(|a| a.starts_with("build.rustflags=["))
        {
            let trimmed = last.trim_end_matches(']');
            *last = format!("{trimmed},{extra}]");
        } else {
            args.push("--config".into());
            args.push(format!("build.rustflags=[{extra}]"));
        }
    }
    Ok(args)
}

/// Build a stampable dynamic-core staticlib archive for a target (`aarch64-apple-darwin` on macOS)
/// supporting full scene admission, typography, native hints, images, and vectors (`LLP 1252` D1.3).
pub fn build_target_dynamic_core_archive(
    out: &Path,
    target: &str,
    deployment_target: Option<&str>,
) -> Result<PathBuf> {
    let piece = "inputs";
    let catalogue = "rust-vectors-admission-images";
    let (_, library) = admit(true, catalogue, piece)?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let directory = out.join(DYNAMIC_DIRECTORY);
    let mut cfgs = vec!["exact_no_scene_colours"];
    if target.ends_with("-darwin") {
        cfgs.extend(["exact_host_appkit", "exact_mac_markdown"]);
    }
    let mut args = dynamic_recipe(archive_path(&directory)?, target, catalogue, piece, &cfgs);
    let mut cargo = catalogue::device_cargo(&root(), &directory, &mut args)?;
    if let Some(deploy) = deployment_target {
        cargo.env("MACOSX_DEPLOYMENT_TARGET", deploy);
    }
    let messages = catalogue::run_recipe_command(&root(), cargo, "cargo", &args)?;
    artifact_archive(&messages, library)
        .ok_or_else(|| Failure::Internal(format!("Cargo reported no {library} archive")))
}

/// Compile one Apple Core-product staticlib archive for `plan` (e.g. `aarch64-apple-darwin`
/// on macOS) and return the path Cargo emitted (`LLP 1252` D1.2, `P11`).
pub fn build_target_core_archive(
    out: &Path,
    plan: &CoreArchivePlan,
    links_source: Option<&str>,
) -> Result<PathBuf> {
    archive(out, plan, links_source)
}

fn archive_command(
    out: &Path,
    plan: &CoreArchivePlan,
    links_source: Option<&str>,
) -> Result<(std::process::Command, Vec<String>)> {
    let generated = links_source
        .map(|source| core_links(out, source))
        .transpose()?;
    let directory = core_directory(out, plan.tier2);
    let mut args = core_archive_recipe(archive_path(&directory)?, plan, generated.as_deref())?;
    let mut cargo = catalogue::device_cargo(&root(), &directory, &mut args)?;
    if let Some(store) = &plan.mac_store {
        if let Some(package) = &plan.mac_store_package {
            package.link(
                out,
                &plan.target,
                plan.deployment_target.as_deref(),
                &mut cargo,
                &mut args,
            )?;
        }
        cargo
            .env("EXACT_MAC_STORE", store)
            .env("EXACT_MAC_STORE_SOURCES", plan.mac_store_sources.join("\n"));
    }
    if let Some(deploy) = &plan.deployment_target {
        cargo.env("MACOSX_DEPLOYMENT_TARGET", deploy);
    }
    Ok((cargo, args))
}

fn archive(out: &Path, plan: &CoreArchivePlan, links_source: Option<&str>) -> Result<PathBuf> {
    let (_, library) = admit(plan.development, &plan.catalogue, &plan.piece)?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let (cargo, args) = archive_command(out, plan, links_source)?;
    let messages = catalogue::run_recipe_command(&root(), cargo, "cargo", &args)?;
    artifact_archive(&messages, library)
        .ok_or_else(|| Failure::Internal(format!("Cargo reported no {library} archive")))
}

/// The chosen static library, where Cargo's own messages say it wrote it.
pub(super) fn artifact_archive(messages: &str, library: &str) -> Option<PathBuf> {
    let archives = messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|row| row["reason"] == "compiler-artifact" && row["target"]["name"] == library)
        .filter_map(|row| {
            let files = row["filenames"].as_array()?;
            let archive = |path: &&str| Path::new(path).extension().is_some_and(|e| e == "a");
            files
                .iter()
                .filter_map(|path| path.as_str())
                .find(archive)
                .map(PathBuf::from)
        });
    archives.last()
}

#[cfg(test)]
#[path = "core_product_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "menu_hooks_tests.rs"]
mod menu_hooks_tests;

#[cfg(test)]
#[path = "orientationlock_tests.rs"]
mod orientationlock_tests;

#[cfg(test)]
#[path = "audio_tests.rs"]
mod audio_tests;
