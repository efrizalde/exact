//! Opt-in Android Tier-2 inline text adapter (`LLP 1186` Q6, `LLP 1186.003`, `LLP 1236.000` D4).
//!
//! Linked only when built with `--features tier2-text --cfg exact_tier2_text` (`P9`).
//! Owns one session-local `AndroidShaper<B>` and environment revision counter (`P12`:
//! zero process-wide state), and encodes settled `Table::GlyphLines` rows plus newly
//! interned font-face keys into the optional `EXGL` scene delta tail.
use crate::core_engine::CoreEngine;
use exact_layout::Shaper;
use exact_scene::{GlyphLines, Revision, Snapshot, Table};
use exact_text_android::{AndroidShaper, AndroidShaperBridge};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Little-endian `"EXGL"` magic marking the optional Tier-2 glyph-lines delta tail,
/// imported from the single-source `scene/tables/exgl.json` generated codec (`P15`).
pub const GLYPH_TAIL_MAGIC: u32 = exact_scene::exgl::GLYPH_TAIL_MAGIC;

/// Session-local incremental face-table cursor (`P12`). Reset on every `whole` delta.
#[derive(Default)]
pub(crate) struct Tier2DeltaState {
    sent_faces: usize,
}

impl Tier2DeltaState {
    pub(crate) fn reset(&mut self) {
        self.sent_faces = 0;
    }
}

trait Tier2SessionOps {
    fn reset_and_bump(&self) -> u64;
    fn face_entries_since(&self, start: usize) -> Vec<(u32, String)>;
    fn face_count(&self) -> usize;
}

struct Tier2HostState<B: AndroidShaperBridge> {
    shaper: Rc<RefCell<AndroidShaper<B>>>,
    env_revision: Cell<u64>,
}

impl<B: AndroidShaperBridge> Tier2SessionOps for Tier2HostState<B> {
    fn reset_and_bump(&self) -> u64 {
        self.shaper.borrow_mut().reset_session_caches();
        let next = self.env_revision.get().wrapping_add(1);
        self.env_revision.set(next);
        next
    }

    fn face_entries_since(&self, start: usize) -> Vec<(u32, String)> {
        let shaper = self.shaper.borrow();
        let faces = shaper.fonts.faces();
        faces
            .iter()
            .enumerate()
            .skip(start)
            .map(|(idx, (key, _))| (idx as u32, key.clone()))
            .collect()
    }

    fn face_count(&self) -> usize {
        self.shaper.borrow().fonts.faces().len()
    }
}

/// Register plan-declared custom font stacks (`stack >= 8`) onto `shaper.fonts` (`LLP 1019`).
fn register_plan_stacks<B: AndroidShaperBridge>(
    shaper: &mut AndroidShaper<B>,
    plan: &exact_plan::Plan,
) {
    use exact_plan::StackMemberKind as K;
    for (idx, stack) in plan.stacks.iter().enumerate().skip(8) {
        let mut members = Vec::with_capacity(stack.members.len as usize);
        for m_id in stack.members.iter() {
            let m = plan.stack_member(m_id);
            match m.kind {
                K::Family => {
                    if let Some(fid) = m.family {
                        let fam = plan.familie(fid);
                        let name = plan.str(fam.name);
                        if !name.is_empty() {
                            members.push(format!("family:{name}"));
                        }
                    }
                }
                K::UiSerif | K::Serif => members.push("serif".to_owned()),
                K::UiMonospace | K::Monospace => members.push("monospace".to_owned()),
                _ => members.push("sans-serif".to_owned()),
            }
        }
        if !members.is_empty() {
            shaper.fonts.register_custom_stack(idx as u16, members);
        }
    }
}

/// Install a session-local `AndroidShaper<B>` on `engine` before opening `/`.
///
/// Under `--cfg exact_core_product`, links already select the plan's exact
/// `driver_*_tier2` constructor, so we attach the shaper late without rebuilding
/// the driver (`P9`). Under dynamic links, we supply `driver_all_with_inline`,
/// which still passes through the single `grid -> math -> typography` chain (`LLP 1236.000` D1).
pub fn install_with_bridge<B: AndroidShaperBridge + 'static>(
    engine: &mut CoreEngine,
    plan: Option<&exact_plan::Plan>,
    bridge: B,
) {
    let mut raw_shaper = AndroidShaper::new(bridge);
    if let Some(p) = plan {
        register_plan_stacks(&mut raw_shaper, p);
    }
    let shaper = Rc::new(RefCell::new(raw_shaper));
    let for_driver = shaper.clone();
    let ops: Box<dyn Tier2SessionOps> = Box::new(Tier2HostState {
        shaper,
        env_revision: Cell::new(0),
    });
    #[cfg(exact_core_product)]
    engine.set_tier2_shaper_attach(
        Box::new(move || {
            let s: Rc<RefCell<dyn Shaper>> = for_driver.clone();
            Box::new(move |driver| exact_core_layout::attach_shaper(driver, s))
        }),
        Box::new(ops),
    );
    #[cfg(not(exact_core_product))]
    engine.set_tier2_layout_factory(
        Box::new(move || {
            let s: Rc<RefCell<dyn Shaper>> = for_driver.clone();
            exact_core_layout::driver_all_with_inline(s)
        }),
        Box::new(ops),
    );
}

/// Install the live JNI `Tier2Shaper` bridge on Android (`target_os = "android"`),
/// querying `Build.VERSION.SDK_INT` via JNI and binding the session-owned `Tier2Shaper`
/// from `TextMeasurer.tier2Shaper` (`P12`).
#[cfg(target_os = "android")]
pub unsafe fn install_jni(
    engine: &mut CoreEngine,
    plan: Option<&exact_plan::Plan>,
    vm: *const *const *const std::ffi::c_void,
    env: *const *const *const std::ffi::c_void,
    measurer: *mut std::ffi::c_void,
) -> bool {
    let sdk_int = crate::jni::tier2::query_sdk_int(env);
    let shaper = crate::jni::tier2::read_measurer_shaper(env, measurer);
    if shaper.is_null() {
        return false;
    }
    let bridge = exact_text_android::jni::JniAndroidShaperBridge::new(vm, env, shaper, sdk_int);
    crate::jni::delete_local_ref(env, shaper);
    let Some(bridge) = bridge else {
        return false;
    };
    install_with_bridge(engine, plan, bridge);
    true
}

/// Clear session-local shaper caches and bump layout `EnvRevision` on configuration
/// changes (`fontScale`, `fontWeightAdjustment`, locale, or registered fonts).
pub fn invalidate_env(engine: &mut CoreEngine) -> u64 {
    let next = match engine
        .tier2_host_handle()
        .and_then(|h| h.downcast_ref::<Box<dyn Tier2SessionOps>>())
    {
        Some(ops) => ops.reset_and_bump(),
        None => return 0,
    };
    engine.set_layout_env_revision(next);
    next
}

/// Append the optional `GLYPH_TAIL_MAGIC` tail block carrying newly interned font-face keys
/// and updated/mounted/removed `EXGL` v3 glyph-line wires to `buf`. Writes 0 bytes when
/// no faces, glyph lines, or removals changed.
pub(crate) fn encode_glyph_lines_tail(
    buf: &mut Vec<u8>,
    whole: bool,
    rev: Option<&Revision>,
    snapshot: &Snapshot,
    engine: &CoreEngine,
    node_entries: &[(u32, u8)],
    delta_state: &mut Tier2DeltaState,
) {
    if whole {
        delta_state.reset();
    }
    let (faces, next_face_count) = engine
        .tier2_host_handle()
        .and_then(|h| h.downcast_ref::<Box<dyn Tier2SessionOps>>())
        .map(|ops| {
            let start = if whole { 0 } else { delta_state.sent_faces };
            let list = ops.face_entries_since(start);
            let total = ops.face_count();
            (list, total)
        })
        .unwrap_or_else(|| (Vec::new(), delta_state.sent_faces));

    let mut updates: Vec<(u32, String)> = Vec::new();
    let mut removed: Vec<u32> = Vec::new();
    if whole || rev.is_none() {
        for &(id, _) in node_entries {
            if let Some((_, wire)) = snapshot.row::<GlyphLines>(id) {
                if !wire.is_empty() {
                    updates.push((id, wire.clone()));
                }
            }
        }
    } else if let Some(rev) = rev {
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        for row in &rev.glyph_lines {
            if seen.insert(row.node) {
                match snapshot.row::<GlyphLines>(row.node) {
                    Some((_, wire)) if !wire.is_empty() => {
                        updates.push((row.node, wire.clone()));
                    }
                    _ => {
                        removed.push(row.node);
                    }
                }
            }
        }
        // Newly mounted or renewed nodes (`mask == MASK_ALL`) must receive their initial
        // glyph lines even if the snapshot row already existed before this delta.
        for &(id, mask) in node_entries {
            if mask == crate::delta::MASK_ALL && seen.insert(id) {
                if let Some((_, wire)) = snapshot.row::<GlyphLines>(id) {
                    if !wire.is_empty() {
                        updates.push((id, wire.clone()));
                    }
                }
            }
        }
        for r in &rev.removals {
            if r.table == Table::GlyphLines as u32 {
                let id = r.key as u32;
                if !seen.contains(&id) {
                    removed.push(id);
                }
            }
        }
    }
    if faces.is_empty() && updates.is_empty() && removed.is_empty() {
        return;
    }
    delta_state.sent_faces = next_face_count;

    buf.extend_from_slice(&GLYPH_TAIL_MAGIC.to_le_bytes());
    buf.extend_from_slice(&(faces.len() as u32).to_le_bytes());
    for (idx, key) in &faces {
        buf.extend_from_slice(&idx.to_le_bytes());
        let kb = key.as_bytes();
        buf.extend_from_slice(&(kb.len() as u32).to_le_bytes());
        buf.extend_from_slice(kb);
    }
    buf.extend_from_slice(&(updates.len() as u32).to_le_bytes());
    for (id, wire) in &updates {
        buf.extend_from_slice(&id.to_le_bytes());
        let wb = wire.as_bytes();
        buf.extend_from_slice(&(wb.len() as u32).to_le_bytes());
        buf.extend_from_slice(wb);
    }
    buf.extend_from_slice(&(removed.len() as u32).to_le_bytes());
    for id in &removed {
        buf.extend_from_slice(&id.to_le_bytes());
    }
}

impl crate::Session {
    /// Boot a compiled plan with an explicit Tier-2 Android shaper bridge (`LLP 1186` Q6).
    pub fn boot_tier2_with_bridge<M: crate::AndroidMeasure, B: AndroidShaperBridge + 'static>(
        plan: &[u8],
        session_id: u64,
        viewport: crate::Viewport,
        insets: crate::SafeAreaInsets,
        measure: M,
        bridge: B,
    ) -> Result<Self, String> {
        Self::boot_tier2_with_bridge_and_kept(
            plan, session_id, viewport, insets, measure, bridge, None,
        )
    }

    /// Boot a compiled plan with an explicit Tier-2 Android shaper bridge and optional persisted
    /// `EXKP` kept-answers image (`LLP 1186` Q6, `LLP 1240.002` D4).
    pub fn boot_tier2_with_bridge_and_kept<
        M: crate::AndroidMeasure,
        B: AndroidShaperBridge + 'static,
    >(
        plan: &[u8],
        session_id: u64,
        viewport: crate::Viewport,
        insets: crate::SafeAreaInsets,
        measure: M,
        bridge: B,
        kept: Option<&[u8]>,
    ) -> Result<Self, String> {
        let (mut engine, decoded_plan) = crate::core_engine::boot_with_plan(
            plan,
            session_id,
            Box::new(crate::CachedMeasure::new(measure)),
            viewport,
        )?;
        install_with_bridge(&mut engine, Some(&decoded_plan), bridge);
        Self::finish_boot(
            engine,
            viewport,
            insets,
            crate::BootInputs {
                kept,
                ..Default::default()
            },
        )
    }

    /// Invalidate Tier-2 Android shaping caches and bump `EnvRevision`.
    pub fn invalidate_tier2_env(&mut self) -> u64 {
        invalidate_env(&mut self.engine)
    }
}
