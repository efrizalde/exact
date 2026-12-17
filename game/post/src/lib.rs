//! Typed full-screen effects a view declares in the order they run.
//!
//! A single-pass effect function receives linear-light colour and returns linear-light
//! colour. The wrapper applies the exact piecewise sRGB transfer once on entry to
//! a chain and once on exit. An identity chain therefore preserves every stored
//! colour byte.

#![forbid(unsafe_code)]

use exact_game_core::data::{self, Data, KeyMap};
use exact_game_core::{components, Component, Look, Owner, Tick, ViewTick};
use exact_game_derive::Data;
use exact_game_render_core::{
    Batch, Changes, Draw, EffectReport, GeometryId, OrderedChange, Pass, PassTarget, Pipeline,
    PipelineId, Producer, Records, Registrar, Reported, Role, Sampled, ScheduledPass,
    ShaderSnippet, VertexFormat, ViewMath,
};
pub use exact_game_render_core::{FieldBlend as ParameterKind, SnippetField};

mod aerial;
mod agx;
mod ao;
mod bloom;
mod builtins;
mod contact_shadows;
mod presets;
mod scale;
mod schedule;
mod steps;
pub use aerial::{aerial_list, AerialPerspective};
pub use agx::{agx_list, AgX};
pub use ao::{ao_list, AmbientOcclusion};
pub use bloom::{bloom_list, Bloom};
pub use builtins::{
    grade_list, list, outline_list, tone_map_list, Grade, Outline, ToneCurve, ToneMap, Vignette,
};
pub use contact_shadows::{contact_shadows_list, ContactShadows};
pub use presets::LookPreset;
pub use scale::{list as scene_scale_list, scene_scale, ScaledScene};
pub use schedule::RegisteredPost;
use schedule::{post_schedule, LitHooks, TimeHooks, LIT, TIME};
pub use steps::{EffectStep, EffectSteps};

const SLOTS: usize = 8;
const PAYLOAD_BYTES: usize = SLOTS * 16 * 2 + 16;
/// What an effect samples: the scene's own target for the first effect, then
/// the two linear targets in turn.
const SOURCES: [&str; 3] = ["post.scene", "post.a", "post.b"];

/// A behaviour broken on purpose, for a check to refuse (development builds).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostSeed {
    /// A parameter update drops the chain's colour transfers.
    TransfersDropped,
    /// The targets between effects are 8-bit, as the scene's.
    NarrowTargets,
    /// Every declaration, at any depth, is namespaced wherever its name is
    /// spelled, members and fields included.
    Unscoped,
    /// Structural effect changes keep the cached schedule.
    DepthRequirementIgnored,
    /// Every view uses the producer's depth-sampling choice.
    ProducerChoosesDepth,
    /// Teardown removes records without returning their payloads.
    PayloadFreeSkipped,
    /// An effect's entry copies its whole payload and fills its parameters at
    /// indices it computes at run time.
    PayloadCopied,
    /// Active TIME effects omit their frame-liveness deadline.
    TimeDeadlineDropped,
    /// Synthesized `single` fallback drops its depth binding on depth-reading step effects.
    SingleFallbackDropsDepth,
}

/// The values an effect function reads. Calls append fields in the record's
/// declaration order; `step` fields retain the older tick until phase one.
#[derive(Default)]
pub struct Parameters {
    values: Vec<[f32; 4]>,
}

impl Parameters {
    fn push(&mut self, value: [f32; 4]) {
        assert!(
            self.values.len() < SLOTS,
            "an effect has at most eight parameter fields"
        );
        self.values.push(value);
    }

    pub fn f32(&mut self, value: f32) {
        self.push([value, 0.0, 0.0, 0.0]);
    }

    pub fn vec3(&mut self, value: [f32; 3]) {
        self.push([value[0], value[1], value[2], 0.0]);
    }

    pub fn colour(&mut self, value: [u8; 4]) {
        self.push(value.map(|v| v as f32 / 255.0));
    }

    pub fn step(&mut self, value: u32) {
        self.push([value as f32, 0.0, 0.0, 0.0]);
    }

    pub fn vec4(&mut self, value: [f32; 4]) {
        self.push(value);
    }
}

/// Typed parameters and either a pass declaration or a WGSL function named `effect` over the post
/// interface. The type is also a view-local look so `ViewPost::post` can declare it.
///
/// A single-pass function's module is private to the effect: its functions, structs,
/// aliases and module-scope `const`, `override` and `var` are namespaced. A
/// function's parameter or local named like one of those is refused at
/// registration (E0276): rename one. Multi-pass modules use their own unique entry and helper names.
pub trait Effect: Look + Data {
    const NAME: &'static str;
    /// Whether this effect reads scene depth.
    const DEPTH: bool = false;
    /// Clear a lit scene to transparent black. With opaque solids and no sky
    /// draw, resolved alpha is their sample coverage. Effects up to the one
    /// that fills the background must preserve this premultiplied colour.
    const SCENE_COVERAGE: bool = false;
    /// Whether this effect reads `exact_globals` or `post_depth` directly (validated with the full post module).
    const GLOBALS: bool = false;
    /// Whether this effect reads `exact_globals.time` and requests per-frame animation ticks when active.
    const TIME: bool = false;
    /// Ordered fractional passes, when this effect needs neighbouring pixels.
    const STEPS: Option<&'static EffectSteps> = None;
    /// A namespaced effect function, or the complete step module when STEPS is set.
    const WGSL: &'static str;
    const FIELDS: &'static [SnippetField];
    fn parameters(&self, out: &mut Parameters);
}

/// Adds post declarations to the per-view function.
pub trait ViewPost {
    /// Appends one effect. Repeated effect types remain distinct.
    fn post<E: Effect>(&mut self, effect: E);
}

impl ViewPost for ViewTick<'_> {
    fn post<E: Effect>(&mut self, effect: E) {
        self.ordered_instance("exact.post").look(effect);
    }
}

struct Entry {
    steps: Option<Box<steps::RegisteredSteps>>,
    depth: bool,
    coverage: bool,
    time: bool,
    id: u64,
    name: &'static str,
    pipelines: Option<[PipelineId; 6]>,
    scene_pipelines: Option<[PipelineId; 6]>,
    snippet: ShaderSnippet,
    look: fn(&mut Registrar<'_>),
    encode: fn(&ShaderSnippet, &OrderedChange<'_>, bool) -> Option<Vec<u8>>,
}

impl Entry {
    fn new<E: Effect>() -> Self {
        let minimum = const {
            match E::STEPS {
                Some(steps) => steps.minimum_output_level(),
                None => None,
            }
        };
        let steps = E::STEPS.map(|steps| {
            let level = minimum.unwrap_or_else(|| {
                panic!(
                    "effect `{}`: declare at least one step with target None to write the chain output",
                    E::NAME
                )
            });
            Box::new(steps::RegisteredSteps::new(steps, level))
        });
        Self {
            steps,
            depth: E::DEPTH,
            coverage: E::SCENE_COVERAGE,
            time: E::TIME,
            id: E::ID,
            name: E::NAME,
            pipelines: None,
            scene_pipelines: None,
            snippet: {
                #[cfg(exact_baked_shaders)]
                {
                    ShaderSnippet::keyed::<E>(
                        E::NAME,
                        const { exact_game_core::data::fnv1a(E::WGSL.as_bytes()) },
                        E::FIELDS,
                    )
                }
                #[cfg(not(exact_baked_shaders))]
                {
                    #[cfg(test)]
                    if E::STEPS.is_none() && !E::GLOBALS && !E::TIME {
                        test_validate::effect_snippet(E::NAME, E::WGSL);
                    }
                    if E::STEPS.is_some() || E::GLOBALS || E::TIME {
                        ShaderSnippet::module::<E>(E::NAME, E::WGSL, E::FIELDS)
                    } else {
                        ShaderSnippet::new::<E>(E::NAME, E::WGSL, E::FIELDS)
                    }
                }
            },
            look: |r| match E::STEPS {
                Some(_) => r.named_look::<E>(E::NAME),
                None => r.look::<E>(),
            },
            encode: |snippet, change, starts_over| {
                let (now, before) = change.pair::<E>()?;
                Some(encoded(
                    snippet,
                    if starts_over {
                        now
                    } else {
                        before.unwrap_or(now)
                    },
                    now,
                ))
            },
        }
    }
}

fn encoded<E: Effect>(snippet: &ShaderSnippet, before: &E, now: &E) -> Vec<u8> {
    let (mut a, mut b) = (Parameters::default(), Parameters::default());
    before.parameters(&mut a);
    now.parameters(&mut b);
    assert_eq!(
        a.values.len(),
        E::FIELDS.len(),
        "effect `{}` must classify every parameter field",
        E::NAME
    );
    assert_eq!(
        a.values.len(),
        b.values.len(),
        "an effect's fields are fixed"
    );
    let mut bytes = snippet.pack::<SLOTS>(&a.values, &b.values);
    bytes.extend([0u8; 12]);
    bytes
}

impl Entry {
    fn register<const MULTI: bool>(
        &mut self,
        r: &mut Registrar<'_>,
        number: usize,
        #[cfg(not(exact_baked_shaders))] source: &mut String,
        #[cfg(not(exact_baked_shaders))] seed: bool,
        #[cfg(not(exact_baked_shaders))] copied: bool,
        lit: bool,
    ) {
        (self.look)(r);
        // Only a native session that records selections needs the digest.
        if r.records_selection() {
            let kind = self.selection_kind(MULTI, lit);
            let digest = self.snippet.digest();
            r.shader_part_named(kind, &[digest as u32, (digest >> 32) as u32], self.name);
        }
        if MULTI && self.steps.is_some() {
            return;
        }
        #[cfg(not(exact_baked_shaders))]
        {
            let function = numbered("post_", number, "_effect");
            source.push_str(&match seed {
                #[cfg(debug_assertions)]
                true => self.snippet.assemble_seeded(numbered("post_", number, "")),
                _ => self.snippet.assemble(numbered("post_", number, "")),
            });
            source.push_str(&shader_stage::<true>(number, &function, copied));
        }
        self.pipelines = Some(effect_pipelines(r, number, true));
    }

    fn bytes(&self, change: &OrderedChange<'_>, starts_over: bool) -> Option<Vec<u8>> {
        (self.encode)(&self.snippet, change, starts_over)
    }

    fn report(&self, bytes: &[u8], phase: f32) -> EffectReport {
        EffectReport {
            name: self.name,
            parameters: self.snippet.blend::<SLOTS>(bytes, phase),
        }
    }
}

fn effect_pipelines(r: &mut Registrar<'_>, number: usize, depth: bool) -> [PipelineId; 6] {
    // Each source has an encoded target followed by a linear target.
    std::array::from_fn(|n| {
        let mut pipeline = Pipeline::new(Role::Color, "post_vertex", &[VertexFormat::Float32])
            .fragment(numbered("post_fragment_", number, ""))
            .depth_write(false)
            .samples(0, SOURCES[n / 2], Sampled::Color)
            .lazy();
        if depth {
            pipeline = pipeline.samples(1, "post.depth", Sampled::Depth);
        }
        if n % 2 == 1 {
            pipeline = pipeline.linear();
        }
        r.pipeline(pipeline)
    })
}

/// An entry's parameters at the frame's phase: each slot read from the payload in
/// place by a constant index, so no copy of the payload or of its slots is indexed at
/// run time, which a tiled GPU's compiler keeps in scratch memory (LLP 1183.014 §3).
#[cfg(not(exact_baked_shaders))]
const PARAMETERS: &str = r#"    let id = in.payload;
    let stepped = post_payloads[id].stepped;
    let values = array<vec4f, 8>(post_value(id, stepped.x, 0u), post_value(id, stepped.x, 1u),
        post_value(id, stepped.x, 2u), post_value(id, stepped.x, 3u), post_value(id, stepped.x, 4u),
        post_value(id, stepped.x, 5u), post_value(id, stepped.x, 6u), post_value(id, stepped.x, 7u));
"#;

#[cfg(not(exact_baked_shaders))]
fn parameters(copied: bool) -> &'static str {
    // The seed: the payload copied whole and its slots filled in a loop.
    #[cfg(debug_assertions)]
    if copied {
        return r#"    let raw = post_payloads[in.payload];
    let stepped = raw.stepped;
    var values: array<vec4f, 8>;
    for (var i = 0u; i < 8u; i++) {
        let step = (stepped.x & (1u << i)) != 0u;
        values[i] = select(mix(raw.before[i], raw.now[i], exact_globals.phase), raw.before[i], step && exact_globals.phase < 1.0);
    }
"#;
    }
    let _ = copied;
    PARAMETERS
}

#[cfg(not(exact_baked_shaders))]
fn shader_stage<const DEPTH: bool>(number: usize, function: &str, copied: bool) -> String {
    let depth = if DEPTH {
        r#"    let limit = vec2i(exact_globals.viewport) - vec2i(1);
    let centre = textureLoad(post_depth, clamp(pixel, vec2i(0), limit), 0);
    let left = textureLoad(post_depth, clamp(pixel - vec2i(i32(max(values[0].x, 1.0)), 0), vec2i(0), limit), 0);
    let right = textureLoad(post_depth, clamp(pixel + vec2i(i32(max(values[0].x, 1.0)), 0), vec2i(0), limit), 0);
    let up = textureLoad(post_depth, clamp(pixel - vec2i(0, i32(max(values[0].x, 1.0))), vec2i(0), limit), 0);
    let down = textureLoad(post_depth, clamp(pixel + vec2i(0, i32(max(values[0].x, 1.0))), vec2i(0), limit), 0);
    let edge = max(max(abs(centre - left), abs(centre - right)), max(abs(centre - up), abs(centre - down)));
"#
    } else {
        "let centre = 0.0; let left = 0.0; let right = 0.0; let edge = 0.0;"
    };
    data::text(&[
        "\n@fragment fn post_fragment_",
        &data::decimal(number as u64),
        r#"(in: PostVertex) -> @location(0) vec4f {
    let at = in.position;
"#,
        parameters(copied),
        "    let pixel = vec2i(at.xy);\n",
        depth,
        r#"    let sampled = textureLoad(post_colour, pixel, 0);
    let linear = select(sampled, vec4f(post_srgb_to_linear(sampled.rgb), sampled.a), stepped.y != 0u);
    let effected = "#,
        function,
        r#"(linear, vec4f(centre, left, right, edge), exact_globals.viewport, at.xy / exact_globals.viewport, values);
    return select(effected, vec4f(post_linear_to_srgb(effected.rgb), effected.a), stepped.z != 0u);
}
"#,
    ])
}

/// `before`, the effect's number, then `after`: a name in the post shader.
fn numbered(before: &str, number: usize, after: &str) -> String {
    data::text(&[before, &data::decimal(number as u64), after])
}

struct Active {
    owner: Owner,
    entry: usize,
    payload: exact_game_render_core::PayloadId,
    bytes: Vec<u8>,
    transitioning: bool,
}

type Schedule = (usize, [u32; 2], bool, bool, bool);

#[derive(Default)]
struct ViewState {
    linear: bool,
    retiring: bool,
    tick: Tick,
    active: Vec<Active>,
    scheduled: Option<Schedule>,
}

type BoxPost = fn(Post) -> Box<dyn Producer>;

/// A producer containing the effects a game permits. `builtins` contains the four
/// effects shipped by this crate; `effect` adds a game's own public effect type.
pub struct Post {
    box_steps: Option<BoxPost>,
    box_lit: Option<BoxPost>,
    multi: Option<Box<exact_game_render_core::StepPipelines>>,
    lit: Option<&'static LitHooks>,
    time: Option<&'static TimeHooks>,
    entries: Vec<Entry>,
    views: KeyMap<u32, ViewState>,
    geometry: Option<GeometryId>,
    seed: Option<PostSeed>,
}

impl Post {
    #[inline]
    pub fn new() -> Self {
        Self {
            box_steps: None,
            box_lit: None,
            multi: None,
            lit: None,
            time: None,
            entries: Vec::new(),
            views: KeyMap::new(),
            geometry: None,
            seed: None,
        }
    }

    /// Enables float scenes for views that request them.
    #[inline]
    pub fn lit(mut self) -> Self {
        self.box_lit = Some(|post| Box::new(RegisteredPost::<false, true>(post, [])));
        self.enable_lit();
        self
    }

    fn enable_lit(&mut self) {
        self.lit = Some(&LIT);
        if !self.entries.iter().any(|entry| entry.id == ToneMap::ID) {
            self.entries.push(Entry::new::<ToneMap>());
        }
    }

    /// Breaks one behaviour, for a check to refuse.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seeded(mut self, seed: PostSeed) -> Self {
        self.seed = Some(seed);
        self
    }

    fn seeded_with(&self, seed: PostSeed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    fn state(&mut self, view: exact_game_core::ViewId) -> &mut ViewState {
        if !self.views.contains_key(view.0) {
            self.views.insert(view.0, ViewState::default());
        }
        self.views.get_mut(view.0).unwrap()
    }

    #[inline]
    pub fn builtins() -> Self {
        Self::new()
            .effect::<Vignette>()
            .effect::<Grade>()
            .effect::<ToneMap>()
            .effect::<Outline>()
    }

    #[inline]
    pub fn effect<E: Effect>(mut self) -> Self {
        if E::STEPS.is_some() {
            self.box_steps = Some(|post| {
                if post.lit.is_some() {
                    Box::new(RegisteredPost::<true, true>(post, []))
                } else {
                    Box::new(RegisteredPost::<true, false>(post, []))
                }
            });
        }
        self.declare::<E>();
        self
    }

    #[doc(hidden)]
    pub fn declare<E: Effect>(&mut self) {
        assert!(
            !self.entries.iter().any(|entry| entry.id == E::ID),
            "effect `{}` was registered twice",
            E::NAME
        );
        if let Some(steps) = E::STEPS {
            steps::validate_declaration::<E>(steps);
            self.multi.get_or_insert_with(Default::default);
        }
        if E::TIME {
            self.time = Some(&TIME);
        }
        self.entries.push(Entry::new::<E>());
    }

    #[doc(hidden)]
    pub fn registered<const MULTI: bool, const LIT: bool>(mut self) -> RegisteredPost<MULTI, LIT> {
        assert_eq!(
            MULTI,
            self.multi.is_some(),
            "declare the steps of every effect"
        );
        if LIT {
            self.enable_lit();
        }
        assert_eq!(
            LIT,
            self.lit.is_some(),
            "declare the scene format of the post producer"
        );
        RegisteredPost::<MULTI, LIT>(self, [])
    }
}

/// Declares a fixed post producer. Each effect supplies its own pass requirements.
#[macro_export]
macro_rules! post {
    (lit; builtins $(, $effect:ty)* $(,)?) => { $crate::post!(@ true, builtins; $($effect),*) };
    (lit; $($effect:ty),* $(,)?) => { $crate::post!(@ true, new; $($effect),*) };
    ($($effect:ty),* $(,)?) => { $crate::post!(@ false, new; $($effect),*) };
    (@ $lit:literal, $initial:ident; $($effect:ty),*) => {{
        let mut post = $crate::Post::$initial();
        $(post.declare::<$effect>();)*
        post.registered::<{false $(|| <$effect as $crate::Effect>::STEPS.is_some())*}, $lit>()
    }};
}

impl Default for Post {
    fn default() -> Self {
        Self::builtins()
    }
}

impl Post {
    fn sync_with<const LIT: bool>(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let Some(view) = out.view() else {
            return;
        };
        if self.views.get(view.0).is_some_and(|state| state.retiring) {
            let state = self.views.remove(view.0).unwrap();
            for active in state.active {
                out.remove(&active.owner, active.entry as u32);
                if !self.seeded_with(PostSeed::PayloadFreeSkipped) {
                    out.free_payload(active.payload);
                }
            }
            return;
        }
        let invalidate = !self.seeded_with(PostSeed::DepthRequirementIgnored);
        let transfers_kept = !self.seeded_with(PostSeed::TransfersDropped);
        self.state(view);
        let state = self.views.get_mut(view.0).unwrap();
        if state.tick != changes.tick() {
            state.tick = changes.tick();
            for active in state
                .active
                .iter_mut()
                .filter(|active| active.transitioning)
            {
                active.bytes.copy_within(SLOTS * 16..SLOTS * 32, 0);
                out.update_payload(active.payload, &active.bytes);
                active.transitioning = false;
            }
        }
        let mut structural = state.scheduled.is_none();
        for change in changes.ordered() {
            let (owner, look) = change.key();
            let Some(entry) = self.entries.iter().position(|entry| entry.id == look) else {
                continue;
            };
            let found = state
                .active
                .iter()
                .position(|active| active.owner == *owner && active.entry == entry);
            if let Some(bytes) = self.entries[entry].bytes(&change, changes.starts_over()) {
                match found {
                    Some(at) => {
                        let transitioning = bytes[..SLOTS * 16] != bytes[SLOTS * 16..SLOTS * 32];
                        let mut bytes = bytes;
                        if transfers_kept {
                            // The chain's ends follow its structure, not a parameter.
                            let flags = SLOTS * 32 + 4..;
                            bytes[flags.clone()].copy_from_slice(&state.active[at].bytes[flags]);
                        }
                        state.active[at].bytes = bytes;
                        state.active[at].transitioning = transitioning;
                        out.update_payload(state.active[at].payload, &state.active[at].bytes);
                    }
                    None => {
                        let payload = out.payload(&bytes);
                        state.active.push(Active {
                            owner: owner.clone(),
                            entry,
                            payload,
                            bytes,
                            transitioning: false,
                        });
                        structural = true;
                    }
                }
            } else if let Some(at) = found {
                let active = state.active.remove(at);
                out.remove(&active.owner, active.entry as u32);
                out.free_payload(active.payload);
                structural = true;
            }
        }
        if structural {
            if invalidate {
                state.scheduled = None;
            }
            if let Some(hooks) = self.lit.filter(|_| LIT) {
                (hooks.sync)(state, &self.entries, out);
            }
            exact_game_core::data::shared_sort_by_key(&mut state.active, |active| {
                active
                    .owner
                    .ordered_ordinal("exact.post")
                    .expect("post declarations use the ordered channel") as u64
            });
            let active_len = state.active.len();
            for (order, active) in state.active.iter_mut().enumerate() {
                let flags = [
                    u32::from(order == 0 && !state.linear),
                    u32::from(order + 1 == active_len),
                ];
                for (offset, flag) in [4usize, 8].into_iter().zip(flags) {
                    active.bytes[offset + SLOTS * 32..offset + SLOTS * 32 + 4]
                        .copy_from_slice(&flag.to_le_bytes());
                }
                out.update_payload(active.payload, &active.bytes);
                out.set(
                    &active.owner,
                    active.entry as u32,
                    Draw::new(order as u64)
                        .payload(active.payload)
                        .words([active.entry as u32, 0]),
                );
            }
        }
    }

    fn register_with<const MULTI: bool, const LIT: bool, const SCALE: bool>(
        &mut self,
        r: &mut Registrar<'_>,
    ) {
        r.name("post");
        if MULTI {
            r.passes(&["post"]);
            r.post_steps::<LIT>();
        } else if LIT {
            r.passes(&["post"]);
            r.lit();
        } else {
            r.post();
        }
        if let Some(hooks) = self.time {
            (hooks.register)(r);
        }
        r.payload(PAYLOAD_BYTES);
        self.geometry = Some(r.geometry(&[VertexFormat::Float32], vec![0; 12], None));
        #[cfg(not(exact_baked_shaders))]
        let mut source = String::from(
            r#"struct PostPayload { before: array<vec4f, 8>, now: array<vec4f, 8>, stepped: vec4u }
@group(1) @binding(0) var<storage, read> post_payloads: array<PostPayload>;
@group(2) @binding(0) var post_colour: texture_2d<f32>;
@group(2) @binding(1) var post_depth: texture_depth_2d;
struct PostVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) payload: u32,
}
@vertex fn post_vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> PostVertex {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    var out: PostVertex;
    out.position = vec4f(p[i], 1.0, 1.0);
    out.payload = exact_record(instance).payload;
    return out;
}
// A parameter slot at the frame's phase, read from the payload in place.
fn post_value(id: u32, stepped: u32, slot: u32) -> vec4f {
    let before = post_payloads[id].before[slot];
    let step = (stepped & (1u << slot)) != 0u;
    return select(mix(before, post_payloads[id].now[slot], exact_globals.phase), before, step && exact_globals.phase < 1.0);
}
fn post_srgb_to_linear(x: vec3f) -> vec3f {
    return select(x / 12.92, pow((x + vec3f(0.055)) / 1.055, vec3f(2.4)), x > vec3f(0.04045));
}
fn post_linear_to_srgb(x: vec3f) -> vec3f {
    return select(x * 12.92, 1.055 * pow(max(x, vec3f(0.0)), vec3f(1.0 / 2.4)) - vec3f(0.055), x > vec3f(0.0031308));
}
"#,
        );
        #[cfg(not(exact_baked_shaders))]
        if MULTI {
            source.push_str("@group(2) @binding(2) var post_extra_0: texture_2d<f32>;\n");
        }
        let seed = self.seeded_with(PostSeed::Unscoped);
        let copied = self.seeded_with(PostSeed::PayloadCopied);
        // The shader's selection: whether it is lit and which seeds it holds, then
        // each effect by its snippet's digest, in order; an effect a game writes is
        // selected as a built-in is.
        let seeds = u32::from(seed) | u32::from(copied) << 1 | u32::from(SCALE) << 2;
        r.shader_part(1, &[u32::from(self.lit.is_some()), seeds]);
        for (number, entry) in self.entries.iter_mut().enumerate() {
            entry.register::<MULTI>(
                r,
                number,
                #[cfg(not(exact_baked_shaders))]
                &mut source,
                #[cfg(not(exact_baked_shaders))]
                seed,
                #[cfg(not(exact_baked_shaders))]
                copied,
                LIT,
            );
        }
        if LIT {
            let count = self.entries.len();
            for (number, entry) in self.entries.iter_mut().enumerate() {
                if entry.has_colour_only_entry() {
                    let variant = count + number;
                    #[cfg(not(exact_baked_shaders))]
                    {
                        let function = numbered("post_", number, "_effect");
                        source.push_str(&shader_stage::<false>(variant, &function, copied));
                    }
                    entry.scene_pipelines = Some(effect_pipelines(r, variant, false));
                }
            }
        }
        if MULTI {
            let drop_single_depth = self.seeded_with(PostSeed::SingleFallbackDropsDepth);
            let pipelines = self.multi.as_mut().unwrap();
            steps::register(
                &mut self.entries,
                #[cfg(not(exact_baked_shaders))]
                &mut source,
                drop_single_depth,
                r,
                pipelines,
            );
        }
        #[cfg(not(exact_baked_shaders))]
        {
            if SCALE {
                source.push_str(include_str!("scale.wgsl"));
            }
            #[cfg(test)]
            test_validate::shader("post", &source, self.time.is_some());
            r.shader(source);
        }
        #[cfg(exact_baked_shaders)]
        r.shader_baked();
    }

    fn schedule_with<const MULTI: bool, const LIT: bool, const N: usize>(
        &mut self,
        view: exact_game_core::ViewId,
        pixels: [u32; 2],
        reversed: bool,
        skipped: bool,
        has_hud: bool,
        filter: &[scale::Stretch; N],
    ) -> Option<Vec<ScheduledPass>> {
        let narrow = self.seeded_with(PostSeed::NarrowTargets);
        let producer_depth = self.seeded_with(PostSeed::ProducerChoosesDepth);
        let state = self.views.get_mut(view.0)?;
        // A resize can keep the same rounded scene but change whether it needs filtering.
        let next = (state.active.len(), pixels, reversed, skipped, has_hud);
        if state.scheduled == Some(next) {
            return None;
        }
        state.scheduled = Some(next);
        let linear = LIT && state.linear;
        let depth = !LIT
            || !(linear || producer_depth)
            || state.active.iter().any(|a| self.entries[a.entry].depth);
        let coverage = linear && state.active.iter().any(|a| self.entries[a.entry].coverage);
        let size = filter
            .first()
            .map_or(pixels, |s| scale::extent(pixels, s.percent));
        let scene = (state.active.len(), size, reversed, skipped, has_hud);
        let mut passes = post_schedule::<LIT>(scene, narrow, linear, depth, coverage);
        if MULTI && self.multi.is_some() {
            steps::expand(state, &self.entries, size, &mut passes);
        }
        if N > 0 && size != pixels && !skipped && !state.active.is_empty() {
            scale::resolve(&mut passes, size, has_hud);
        }
        Some(passes)
    }

    fn draw_with<const MULTI: bool, const LIT: bool>(&self, _: Role, pass: &mut Pass<'_>) {
        let (Some(view), Some(order)) = (pass.view(), pass.post()) else {
            return;
        };
        let Some(state) = self.views.get(view.0) else {
            return;
        };
        let pipeline = match if MULTI { pass.step() } else { None } {
            Some(pipeline) => pipeline,
            None => {
                let Some(active) = state.active.get(order as usize) else {
                    return;
                };
                let source = SOURCES
                    .iter()
                    .position(|name| pass.reads(name))
                    .expect("an effect reads a post target");
                let linear = matches!(pass.target(), PassTarget::Linear(..));
                let entry = &self.entries[active.entry];
                let pipelines =
                    if LIT && state.linear || self.seeded_with(PostSeed::ProducerChoosesDepth) {
                        entry.scene_pipelines.or(entry.pipelines)
                    } else {
                        entry.pipelines
                    };
                pipelines.unwrap()[source * 2 + usize::from(linear)]
            }
        };
        pass.draw(
            Batch::new(pipeline, self.geometry.expect("registered post geometry"))
                .range(0, 3)
                .keys(order as u64..order as u64 + 1),
        );
    }
}

impl Entry {
    fn has_colour_only_entry(&self) -> bool {
        !self.depth && self.steps.is_none()
    }

    fn selection_kind(&self, multi: bool, lit: bool) -> u32 {
        if multi && self.steps.is_some() {
            if self.depth {
                5 // Depth-reading multi-pass module, appended after the namespaced effects.
            } else {
                3 // Colour-only multi-pass module, appended after the namespaced effects.
            }
        } else if lit && !self.has_colour_only_entry() {
            4 // No colour-only fragment for this effect in a lit view.
        } else {
            2
        }
    }
}

#[cfg(all(test, not(exact_baked_shaders)))]
mod test_validate {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    pub(super) fn effect_snippet(name: &str, source: &str) {
        let check = format!(
            "{source}\nfn exact_check_signature() {{ let exact_value: vec4f = effect(vec4f(0.0), vec4f(0.0), vec2f(0.0), vec2f(0.0), array<vec4f, 8>()); }}"
        );
        run(name, &check);
    }

    pub(super) fn shader(name: &str, source: &str, with_time: bool) {
        let whole = if with_time {
            exact_game_render_core::Shader::assemble_with_time("snippet", source)
        } else {
            exact_game_render_core::Shader::assemble("snippet", source)
        };
        run(name, &whole.text);
    }

    fn run(name: &str, source: &str) {
        let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|error| {
            panic!(
                "effect `{name}`, WGSL diagnostic: {}",
                error.emit_to_string(source)
            )
        });
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|error| {
                panic!("effect `{name}` has an invalid signature or module: {error}")
            });
    }
}

#[cfg(test)]
mod tests;
