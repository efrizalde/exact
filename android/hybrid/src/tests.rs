use super::*;
#[cfg(all(exact_native, exact_scene_admission))]
use crate::delta::{
    MASK_CHILDREN, MASK_CLIP, MASK_GEOM, MASK_META_STR, MASK_PAINT, MASK_SCROLL, MASK_TEXT_STR,
    MASK_TEXT_STYLE,
};
use exact_scene::flag;
#[cfg(all(exact_native, exact_scene_admission))]
use exact_scene::Material;

fn find_scroll(snap: &Snapshot, id: u32) -> Option<u32> {
    let item = snap.item(id)?;
    if item.node.flags & flag::SCROLLS != 0 {
        return Some(id);
    }
    for &c in &item.children {
        if let Some(found) = find_scroll(snap, c) {
            return Some(found);
        }
    }
    None
}

#[test]
fn short_java_strings_borrow_only_the_encoded_prefix() {
    let mut scratch = [0xffff; 64];
    for text in [
        "",
        "coffee",
        "10000,10000",
        "ab\0🚀",
        &"é".repeat(32),
        &"a".repeat(64),
    ] {
        let units = fields::java_units(text, &mut scratch);
        assert!(matches!(units, std::borrow::Cow::Borrowed(_)), "{text:?}");
        assert_eq!(fields::decode_utf16_strict(&units).as_deref(), Some(text));
    }
    for text in ["a".repeat(65), "🚀".repeat(40)] {
        let units = fields::java_units(&text, &mut scratch);
        assert_eq!(
            fields::decode_utf16_strict(&units).as_deref(),
            Some(text.as_str())
        );
    }
}

#[test]
fn seeded_dropped_quiet_interval_is_detected() {
    let src = r##"
type Row = {
  id: string,
  title: string,
}

source fetchRows() -> Row[200]:
  url "http://127.0.0.1:8787/rows"

component App:
  resource rows = fetchRows() as shape Row[200] else empty()
  view:
    column width="100%" height="100%":
      list virtualized=true flex=1 min-height=0 width="100%" estimated-item-height=48:
        for row in rows key=row.id:
          column width="100%" height=48:
            text row.title
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = session.take_and_acknowledge_delta();
    let reqs = session.take_http_requests();
    let rows: Vec<String> = (1..=100)
        .map(|i| format!(r#"{{"id":"r-{i}","title":"Item #{i}"}}"#))
        .collect();
    let body = format!("[{}]", rows.join(",")).into_bytes();
    assert!(session.complete_http(
        reqs[0].id,
        200,
        vec![("content-type".into(), "application/json".into())],
        body,
        10,
    ));
    let _ = session.take_and_acknowledge_delta();
    let list_id = session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_scroll(session.snapshot(), root))
        .expect("list node");
    assert!(session.scroll(list_id, 1.0, 15));
    let _ = session.take_and_acknowledge_delta();
    let (lo, hi) = session.quiet_interval(list_id).unwrap();
    let revision = session.snapshot().header.revision;
    let generation = session.snapshot().header.generation;
    session.encode_whole_from_snapshot(revision, generation);
    let original = session.delta_buf.clone();
    assert_eq!(session.prev_quiet[&list_id], (lo, hi, false));
    session.seed_drop_quiet_interval = true;
    session.encode_whole_from_snapshot(revision, generation);
    assert_ne!(original, session.delta_buf);
    assert_eq!(session.quiet_interval(list_id), None);
    assert_eq!(
        session.prev_quiet[&list_id],
        (f32::INFINITY, f32::NEG_INFINITY, false)
    );
}

#[test]
fn dark_mode_switches_light_dark_paint_and_refuses_seeded_ignore() {
    let src = r##"
component App
  view
    column width="100%" height="100%" background-color="light-dark(#ffffff, #000000)"
      text "Theme" color="light-dark(#111111, #eeeeee)"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let light_delta = session
        .take_and_acknowledge_delta()
        .expect("initial light delta")
        .to_vec();
    assert_eq!(light_delta[12], 1);
    assert!(session.set_dark(true), "dark toggle registers change");
    let dark_delta = session
        .take_and_acknowledge_delta()
        .expect("dark theme refresh delta")
        .to_vec();
    assert_eq!(dark_delta[12], 1, "theme flip emits whole refresh delta");
    assert_ne!(
        light_delta, dark_delta,
        "dark theme encodes distinct palette colors"
    );
    assert!(!session.set_dark(true), "same scheme is a no-op");
    assert!(session.take_and_acknowledge_delta().is_none());

    session.seed_ignore_dark = true;
    assert!(
        !session.set_dark(false),
        "seeded dark ignore suppresses theme toggle"
    );
}

#[cfg(all(exact_native, exact_scene_admission))]
#[test]
fn colour_scope_overrides_host_scheme_for_material_paint_and_text_and_refuses_seed() {
    let src = r##"
component App
  state scheme = "dark"
  action toggle
    scheme = scheme == "dark" ? "normal" : "dark"
  view
    column width="100%" height="100%" color-scheme=scheme
      box backgroundMaterial="glass" width=120 height=44
        text "GlassLabel" color="light-dark(#111111, #eeeeee)"
      button press=toggle width=120 height=44
        text "Toggle"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let scoped_delta = session
        .take_and_acknowledge_delta()
        .expect("initial dark-scoped delta on light host")
        .to_vec();

    // Find glass box and text node.
    let glass_id = session
        .snapshot()
        .all_reading_order()
        .into_iter()
        .find(|&id| session.snapshot().row::<Material>(id).is_some())
        .expect("material node");
    assert!(
        material::effective_dark(session.snapshot(), glass_id, false, false),
        "color-scheme=\"dark\" ancestor resolves effective_dark=true on light host"
    );
    assert!(
        !material::effective_dark(session.snapshot(), glass_id, false, true),
        "seeded ignore falls back to host_dark=false"
    );

    // Re-encoding with seed_ignore_colour_scope produces distinct light-mode bytes.
    session.seed_ignore_colour_scope = true;
    session.encode_whole_from_snapshot(
        session.snapshot().header.revision,
        session.snapshot().header.generation,
    );
    assert_ne!(
        scoped_delta, session.delta_buf,
        "ignoring ColourScope changes encoded material/text colours"
    );
    session.seed_ignore_colour_scope = false;

    // Removing the ColourScope row dynamically (`color-scheme="normal"`) reverts descendants to host Light.
    let btn_id = session
        .snapshot()
        .all_reading_order()
        .into_iter()
        .find(|&id| {
            session
                .snapshot()
                .item(id)
                .is_some_and(|i| i.node.flags & flag::PRESSABLE != 0)
        })
        .expect("button node");
    let btn_gen = session.snapshot().item(btn_id).unwrap().node.generation;
    assert!(session.press(session.snapshot().header.revision, btn_id, btn_gen, 10));
    let removed_delta = session
        .take_and_acknowledge_delta()
        .expect("delta after removing ColourScope")
        .to_vec();
    assert!(
        !material::effective_dark(session.snapshot(), glass_id, false, false),
        "removing ColourScope reverts effective_dark to host Light"
    );
    assert_eq!(removed_delta[12], 0, "removal emits incremental delta");
    // Decode node entries from removed_delta and assert glass_id carries light fallback paint.
    let mut at = 8 + 4 + 1;
    let u32_at = |b: &[u8], i: &mut usize| -> u32 {
        let v = u32::from_le_bytes(b[*i..*i + 4].try_into().unwrap());
        *i += 4;
        v
    };
    let skip_ids = |b: &[u8], i: &mut usize| {
        let n = u32_at(b, i) as usize;
        *i += n * 4;
    };
    let skip_str = |b: &[u8], i: &mut usize| {
        let n = u32_at(b, i) as usize;
        *i += n;
    };
    skip_ids(&removed_delta, &mut at); // roots
    skip_ids(&removed_delta, &mut at); // removed
    skip_ids(&removed_delta, &mut at); // renewed
    let count = u32_at(&removed_delta, &mut at) as usize;
    let mut glass_bg_after = None;
    for _ in 0..count {
        let id = u32_at(&removed_delta, &mut at);
        let mask = removed_delta[at];
        at += 1;
        if mask & MASK_GEOM != 0 {
            at += 4 + 1 + 1 + 4 + 4 + 16 + 1;
        }
        if mask & MASK_PAINT != 0 {
            let bg = u32_at(&removed_delta, &mut at);
            if id == glass_id {
                glass_bg_after = Some(bg);
            }
            at += 16 + 16 + 16;
        }
        if mask & MASK_TEXT_STYLE != 0 {
            at += 4 + 4 + 2 + 4 + 1 + 1 + 4 + 1 + 2;
        }
        if mask & MASK_CLIP != 0 {
            at += 1 + 16;
        }
        if mask & MASK_SCROLL != 0 {
            at += 16;
        }
        if mask & MASK_CHILDREN != 0 {
            skip_ids(&removed_delta, &mut at);
        }
        if mask & MASK_TEXT_STR != 0 {
            skip_str(&removed_delta, &mut at);
        }
        if mask & MASK_META_STR != 0 {
            skip_str(&removed_delta, &mut at);
            skip_str(&removed_delta, &mut at);
            skip_str(&removed_delta, &mut at);
            skip_str(&removed_delta, &mut at);
            let has_hints = removed_delta[at];
            at += 1;
            if has_hints != 0 {
                at += 8;
            }
        }
    }
    let glass = exact_core_plan::vocab::material("glass").expect("glass vocab");
    let glass_light_argb = crate::delta::rgba_to_argb(u32::from_be_bytes(glass.light));
    assert_eq!(
        glass_bg_after,
        Some(glass_light_argb),
        "removing ColourScope must repaint descendant glass node with light fallback paint"
    );
}

#[test]
fn incremental_delta_omits_unchanged_fields_and_seeded_full_is_larger() {
    let src = r##"
component App
  state count = 0
  action inc
    count = count + 1
  view
    column width="100%" height="100%" background-color="#ffffff"
      button press=inc testId="inc-btn"
        text `Count: ${count}` color="#111111" testId="count-label"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = session.take_and_acknowledge_delta().expect("initial whole");
    fn find_pressable(snap: &Snapshot, id: u32) -> Option<(u32, u32)> {
        let item = snap.item(id)?;
        if item.node.flags & flag::PRESSABLE != 0 {
            return Some((id, item.node.generation));
        }
        item.children.iter().find_map(|&c| find_pressable(snap, c))
    }
    let btn = session
        .roots()
        .iter()
        .copied()
        .find_map(|root| find_pressable(session.snapshot(), root))
        .expect("pressable button");
    let rev = session.snapshot().header.revision;
    let identifiers = session.test_id_cursor;
    assert!(session.press(rev, btn.0, btn.1, 10));
    let compact = session
        .take_and_acknowledge_delta()
        .expect("compact delta")
        .to_vec();
    assert_eq!(compact[12], 0, "incremental delta");
    assert_eq!(
        session.test_id_cursor, identifiers,
        "a delta that writes no identifier reads none"
    );

    session.seed_force_full_delta = true;
    let rev2 = session.snapshot().header.revision;
    assert!(session.press(rev2, btn.0, btn.1, 20));
    let full = session
        .take_and_acknowledge_delta()
        .expect("seeded full delta")
        .to_vec();
    assert_ne!(session.test_id_cursor, identifiers);
    assert!(
        compact.len() < full.len(),
        "compact bitmask delta ({}) must be smaller than seeded full delta ({})",
        compact.len(),
        full.len()
    );
}

#[cfg(exact_native)]
#[test]
fn gesture_table_projects_into_hybrid_delta() {
    let src = r##"
component App
  view
    column width="100%" height="100%"
      column width=200 height=80 gesture="swipe(both, knee=64, commit=110)"
        text "Swipe me"
"##;
    let plan = contract::compile(src).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let delta = session
        .take_and_acknowledge_delta()
        .expect("initial delta")
        .to_vec();
    let needle = b"swipe(both, knee=64, commit=110)";
    assert!(
        delta.windows(needle.len()).any(|w| w == needle),
        "expected encoded delta to carry Table::Gesture spec"
    );
}

#[cfg(all(exact_native, exact_canvas_images, exact_dynamic_colours))]
#[test]
fn plant_life_contract_hud_surface_record_and_post_message_round_trip() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let plan = contract::compile_path(&manifest_dir.join("../../apps/plant-life/app.contract"))
        .expect("compile plant-life")
        .encode();
    let viewport = Viewport {
        width: 412.0,
        height: 915.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = session
        .take_and_acknowledge_delta()
        .expect("initial plant-life delta");

    // Seeded check: an unknown surface target must not emit HUD state changes.
    let _ = session.set_surface_record("other", r#"{"coins":999}"#);
    assert!(
        session.take_and_acknowledge_delta().is_none(),
        "unknown surface target must emit no HUD delta"
    );
    assert!(session.take_surface_message().is_none());

    // Push a live HUD JSON snapshot for exactSurface("world") and confirm coins text updates.
    let hud_json = r#"{"coins":77,"heldName":"Tulip","heldCount":3,"water":2,"waterMax":3,"food":1,"foodMax":3,"bag":0,"bagValue":0,"timeLabel":"04:15","sky":"Clear","lookName":"Art pass","overview":false,"closeup":false,"note":"","promptTitle":"Plant Tulip","promptHint":"Tap Act","actLabel":"Act (E)","actReady":true,"waterLabel":"Water (R)","feedLabel":"Feed (F)","harvestLabel":"Harvest All","harvestReady":false,"shop":[],"bagItems":[],"market":[],"garden":[],"restockS":45}"#;
    assert!(session.set_surface_record("world", hud_json));
    let delta = session
        .take_and_acknowledge_delta()
        .expect("delta after surface record")
        .to_vec();
    assert!(
        delta.windows(b"77c".len()).any(|w| w == b"77c"),
        "expected updated HUD delta to carry 77c from surface record"
    );

    // Press the Overview button (testId="btn-overview") and confirm postMessage("overview", "world").
    let overview_id = session
        .test_ids
        .iter()
        .find_map(|(&id, name)| (name == "btn-overview").then_some(id))
        .expect("btn-overview testId");
    let gen = session
        .snapshot()
        .item(overview_id)
        .unwrap()
        .node
        .generation;
    let rev = session.snapshot().header.revision;
    assert!(session.press(rev, overview_id, gen, 50));
    let msg = session
        .take_surface_message()
        .expect("surface message emitted by btn-overview");
    assert_eq!(msg, ("world".to_string(), "overview".to_string()));
    assert!(session.take_surface_message().is_none());
}

#[cfg(all(feature = "tier2-text", exact_tier2_text))]
#[test]
fn tier2_android_session_emits_exgl_v3_tail_and_invalidates_env() {
    use exact_text_android::{AndroidShaperBridge, HostGlyph, HostShapeRequest, HostShapedRun};

    struct MockBridge;
    impl AndroidShaperBridge for MockBridge {
        fn shape_run(&mut self, req: &HostShapeRequest<'_>) -> HostShapedRun {
            let utf16: Vec<u16> = req.context.encode_utf16().collect();
            let end = (req.target_utf16_start + req.target_utf16_len).min(utf16.len());
            let mut glyphs = Vec::with_capacity(end.saturating_sub(req.target_utf16_start));
            let mut total = 0.0f32;
            let scale = if req.weight >= 600 { 0.62 } else { 0.55 };
            for (i, &u) in utf16[req.target_utf16_start..end].iter().enumerate() {
                let adv = if u == b' ' as u16 {
                    req.size * 0.3
                } else {
                    req.size * scale
                };
                glyphs.push(HostGlyph {
                    id: u32::from(u),
                    face_key: req.face_key.to_owned(),
                    advance: adv,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    utf16_index: (req.target_utf16_start + i) as u32,
                });
                total += adv;
            }
            HostShapedRun {
                total_advance: total,
                glyphs,
            }
        }
        fn font_metrics(
            &mut self,
            _face_key: &str,
            size: f32,
            _weight: u16,
        ) -> exact_layout::FontMetrics {
            exact_layout::FontMetrics {
                ascent: size * 0.82,
                descent: size * 0.22,
                line_gap: 0.0,
                x_height: size * 0.5,
                alphabetic_baseline: 0.0,
                ideographic_baseline: -(size * 0.22),
                hanging_baseline: size * 0.82,
            }
        }
        fn word_boundaries(&mut self, _text: &str, _lang_tag: &str) -> Option<Vec<usize>> {
            None
        }
        fn provider_version(&self) -> String {
            "mock-android-test".to_owned()
        }
    }

    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/tier2-text/app.contract");
    let plan = contract::compile_path(&path)
        .expect("compile tier2-text")
        .encode();
    let mut session = Session::boot_tier2_with_bridge(
        &plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
        MockBridge,
    )
    .expect("boot tier2 android session");
    let delta = session
        .take_and_acknowledge_delta()
        .expect("initial tier2 delta")
        .to_vec();
    let magic = crate::tier2_text::GLYPH_TAIL_MAGIC.to_le_bytes();
    let pos = delta
        .windows(4)
        .rposition(|w| w == magic)
        .expect("delta must carry EXGL glyph-lines tail");
    let face_count = u32::from_le_bytes(delta[pos + 4..pos + 8].try_into().unwrap());
    assert!(
        face_count >= 2,
        "expected system + bold/serif/mono faces, got {face_count}"
    );
    assert!(
        delta[pos..].windows(4).any(|w| w == b"RVhH"),
        "expected base64 EXGL payload in Android Tier-2 delta tail"
    );
    // Decode every EXGL v3 payload from the tail and verify the multi-run paragraph.
    let mut at = pos + 8;
    for _ in 0..face_count {
        at += 4;
        let len = u32::from_le_bytes(delta[at..at + 4].try_into().unwrap()) as usize;
        at += 4 + len;
    }
    let glyph_count = u32::from_le_bytes(delta[at..at + 4].try_into().unwrap());
    at += 4;
    let mut found_multirun = None;
    let decode_b64 = |input: &[u8]| -> Vec<u8> {
        let val = |b: u8| -> u8 {
            match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => 0,
            }
        };
        let mut out = Vec::new();
        for c in input.chunks(4) {
            let a = val(c[0]);
            let b = val(c[1]);
            out.push((a << 2) | (b >> 4));
            if c.len() > 2 && c[2] != b'=' {
                let d = val(c[2]);
                out.push((b << 4) | (d >> 2));
                if c.len() > 3 && c[3] != b'=' {
                    let e = val(c[3]);
                    out.push((d << 6) | e);
                }
            }
        }
        out
    };
    for _ in 0..glyph_count {
        let _node = u32::from_le_bytes(delta[at..at + 4].try_into().unwrap());
        let len = u32::from_le_bytes(delta[at + 4..at + 8].try_into().unwrap()) as usize;
        at += 8;
        let raw = decode_b64(&delta[at..at + len]);
        at += len;
        if raw.len() >= 16 && &raw[0..4] == b"EXGL" {
            let tlen = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
            let src = std::str::from_utf8(&raw[16..16 + tlen]).unwrap_or("");
            if src.contains("Inline runs:") {
                let mut cur = 16 + tlen;
                let lcount = u32::from_le_bytes(raw[8..12].try_into().unwrap());
                let mut runs_info = Vec::new();
                for li in 0..lcount {
                    cur += 20;
                    let rcount = u32::from_le_bytes(raw[cur..cur + 4].try_into().unwrap());
                    cur += 4;
                    for _ in 0..rcount {
                        let face = u32::from_le_bytes(raw[cur..cur + 4].try_into().unwrap());
                        let color = u32::from_le_bytes(raw[cur + 8..cur + 12].try_into().unwrap());
                        let deco = raw[cur + 12];
                        let gc = u32::from_le_bytes(raw[cur + 13..cur + 17].try_into().unwrap());
                        cur += 17;
                        let mut first_src = u32::MAX;
                        let mut last_src = 0u32;
                        for _ in 0..gc {
                            let s0 =
                                u32::from_le_bytes(raw[cur + 14..cur + 18].try_into().unwrap());
                            let s1 =
                                u32::from_le_bytes(raw[cur + 18..cur + 22].try_into().unwrap());
                            first_src = first_src.min(s0);
                            last_src = last_src.max(s1);
                            cur += 22;
                        }
                        let snippet = src
                            .get(first_src as usize..last_src as usize)
                            .unwrap_or("?");
                        runs_info.push((li, face, color, deco, gc, snippet.to_owned()));
                    }
                }
                found_multirun = Some((src.to_owned(), lcount, runs_info));
            }
        }
    }
    let (src, _lcount, runs_info) = found_multirun.expect("multi-run paragraph EXGL must exist");
    assert_eq!(
        src,
        "Inline runs: bold, serif italic, monospace, underlined, and struck in one paragraph."
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, face, _, _, _, s)| *face != 0 && s == "bold"),
        "expected distinct bold face on strong 'bold' run, got {runs_info:?}"
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, face, _, _, _, s)| *face != 0 && s == "serif italic"),
        "expected serif-italic face on em 'serif italic' run, got {runs_info:?}"
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, face, color, _, _, s)| *face != 0 && *color != 0 && s == "monospace"),
        "expected monospace face + color on 'monospace' run, got {runs_info:?}"
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, _, color, deco, _, s)| *color != 0 && *deco == 1 && s == "underlined"),
        "expected blue underline on 'underlined' run, got {runs_info:?}"
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, _, color, deco, _, s)| *color != 0 && *deco == 2 && s == "struck"),
        "expected gray line-through on 'struck' run, got {runs_info:?}"
    );
    assert!(
        runs_info
            .iter()
            .any(|(_, _, _, _, _, s)| s.contains("paragraph")),
        "expected trailing 'in one paragraph.' glyphs, got {runs_info:?}"
    );
    assert_eq!(session.invalidate_tier2_env(), 1);
    assert_eq!(session.invalidate_tier2_env(), 2);
}

#[test]
fn reparented_subtree_updates_wire_inert_incrementally() {
    use exact_scene::{Header, Kind, Node, Revision, SCHEMA};

    let plan = contract::compile("component App\n  view\n    column\n      text \"boot\"\n")
        .unwrap()
        .encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = session.take_and_acknowledge_delta();

    let mk_node = |id: u32, flags: u32, off: u32, cnt: u32| Node {
        node: id,
        generation: 1,
        kind: Kind::Box as u32,
        flags,
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 40.0,
        children_offset: off,
        children_count: cnt,
    };
    let parse_geom_inert = |delta: &[u8]| -> HashMap<u32, bool> {
        let u32_at = |at: usize| u32::from_le_bytes(delta[at..at + 4].try_into().unwrap());
        let mut at = 13;
        for _ in 0..3 {
            let n = u32_at(at) as usize;
            at += 4 + n * 4;
        }
        let count = u32_at(at) as usize;
        at += 4;
        let mut out = HashMap::new();
        for _ in 0..count {
            let id = u32_at(at);
            at += 4;
            let mask = delta[at];
            at += 1;
            if mask & (1 << 0) != 0 {
                out.insert(id, delta[at + 30] & 1 != 0);
                at += 31;
            }
            if mask & (1 << 1) != 0 {
                at += 52;
            }
            if mask & (1 << 2) != 0 {
                at += 23;
            }
            if mask & (1 << 3) != 0 {
                at += 17;
            }
            if mask & (1 << 4) != 0 {
                at += 16;
            }
            if mask & (1 << 5) != 0 {
                let c = u32_at(at) as usize;
                at += 4 + c * 4;
            }
            if mask & (1 << 6) != 0 {
                let len = u32_at(at) as usize;
                at += 4 + len;
            }
            if mask & (1 << 7) != 0 {
                for _ in 0..4 {
                    let len = u32_at(at) as usize;
                    at += 4 + len;
                }
                let hints = delta[at];
                at += 1 + if hints == 1 { 8 } else { 0 };
            }
        }
        out
    };

    // Whole revision 10: root 1 -> [inert parent 2 -> [child 4 -> [grandchild 5]], live parent 3].
    let rev1 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 10,
            base: 0,
            whole: 1,
            roots: 1,
            ..Header::default()
        },
        // [root=1, 1's children=[2,3], 2's children=[4], 4's children=[5]]
        children: vec![1, 2, 3, 4, 5],
        nodes: vec![
            mk_node(1, 0, 1, 2),
            mk_node(2, flag::AUTHOREDINERT, 3, 1),
            mk_node(3, 0, 0, 0),
            mk_node(4, 0, 4, 1),
            mk_node(5, 0, 0, 0),
        ],
        ..Revision::default()
    };
    session.snapshot = Snapshot::default();
    session.snapshot.apply(&rev1).expect("apply whole rev1");
    session.encode_delta(&rev1, &[], false);
    let init = parse_geom_inert(&session.delta_buf);
    assert_eq!(init.get(&2), Some(&true));
    assert_eq!(init.get(&4), Some(&true));
    assert_eq!(init.get(&5), Some(&true));

    // Incremental revision 11: reparent retained subtree 4 -> 5 from inert parent 2 to live parent 3
    // (`Snapshot::apply` requires moved node 4 in `rev.nodes`; descendant 5 is untouched).
    // Both 4 and untouched grandchild 5 MUST emit MASK_GEOM with inert=false.
    let rev2 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 11,
            base: 10,
            whole: 0,
            roots: 1,
            ..Header::default()
        },
        children: vec![1, 4, 5],
        nodes: vec![
            mk_node(2, flag::AUTHOREDINERT, 0, 0),
            mk_node(3, 0, 1, 1),
            mk_node(4, 0, 2, 1),
        ],
        ..Revision::default()
    };
    session.snapshot.apply(&rev2).expect("apply reparent rev2");
    session.encode_delta(&rev2, &[], false);
    let moved_out = parse_geom_inert(&session.delta_buf);
    assert_eq!(
        moved_out.get(&4),
        Some(&false),
        "reparented child clears inert"
    );
    assert_eq!(
        moved_out.get(&5),
        Some(&false),
        "untouched grandchild clears inert"
    );
    assert!(!session.sent_inert.contains(&4));
    assert!(!session.sent_inert.contains(&5));

    // Incremental revision 12: move 4 -> 5 back under inert parent 2 (descendant 5 untouched).
    let rev3 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 12,
            base: 11,
            whole: 0,
            roots: 1,
            ..Header::default()
        },
        children: vec![1, 4, 5],
        nodes: vec![
            mk_node(2, flag::AUTHOREDINERT, 1, 1),
            mk_node(3, 0, 0, 0),
            mk_node(4, 0, 2, 1),
        ],
        ..Revision::default()
    };
    session.snapshot.apply(&rev3).expect("apply reparent rev3");
    session.encode_delta(&rev3, &[], false);
    let moved_back = parse_geom_inert(&session.delta_buf);
    assert_eq!(
        moved_back.get(&4),
        Some(&true),
        "reparented child restores inert"
    );
    assert_eq!(
        moved_back.get(&5),
        Some(&true),
        "untouched grandchild restores inert"
    );
    assert!(session.sent_inert.contains(&4));
    assert!(session.sent_inert.contains(&5));
}

#[test]
fn in_place_replacement_and_deep_chain_propagate_wire_inert_accurately() {
    use exact_scene::{Entry, Header, Kind, Node, Presentation, Removal, Revision, Table, SCHEMA};

    let plan = contract::compile("component App\n  view\n    column\n      text \"boot\"\n")
        .unwrap()
        .encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = session.take_and_acknowledge_delta();

    let mk_node = |id: u32, gen: u32, flags: u32, off: u32, cnt: u32| Node {
        node: id,
        generation: gen,
        kind: Kind::Box as u32,
        flags,
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 40.0,
        children_offset: off,
        children_count: cnt,
    };
    let parse_geom_inert = |delta: &[u8]| -> HashMap<u32, bool> {
        let u32_at = |at: usize| u32::from_le_bytes(delta[at..at + 4].try_into().unwrap());
        let mut at = 13;
        for _ in 0..3 {
            let n = u32_at(at) as usize;
            at += 4 + n * 4;
        }
        let count = u32_at(at) as usize;
        at += 4;
        let mut out = HashMap::new();
        for _ in 0..count {
            let id = u32_at(at);
            at += 4;
            let mask = delta[at];
            at += 1;
            if mask & (1 << 0) != 0 {
                out.insert(id, delta[at + 30] & 1 != 0);
                at += 31;
            }
            if mask & (1 << 1) != 0 {
                at += 52;
            }
            if mask & (1 << 2) != 0 {
                at += 23;
            }
            if mask & (1 << 3) != 0 {
                at += 17;
            }
            if mask & (1 << 4) != 0 {
                at += 16;
            }
            if mask & (1 << 5) != 0 {
                let c = u32_at(at) as usize;
                at += 4 + c * 4;
            }
            if mask & (1 << 6) != 0 {
                let len = u32_at(at) as usize;
                at += 4 + len;
            }
            if mask & (1 << 7) != 0 {
                for _ in 0..4 {
                    let len = u32_at(at) as usize;
                    at += 4 + len;
                }
                let hints = delta[at];
                at += 1 + if hints == 1 { 8 } else { 0 };
            }
        }
        out
    };

    // 1. In-place replacement of an inert parent (id=2, gen 1 -> gen 2 non-inert) while retaining
    //    untouched child 4, plus in-place replacement of modal entry node 3 (gen 1 -> gen 2)
    //    without touching rev.entries, followed by toggling ancestor 1 inert=true.
    let rev1 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 10,
            base: 0,
            whole: 1,
            roots: 1,
            ..Header::default()
        },
        // root 1 -> [2, 3], 2 -> [4], 3 (modal entry) -> [5]
        children: vec![1, 2, 3, 4, 5],
        nodes: vec![
            mk_node(1, 1, 0, 1, 2),
            mk_node(2, 1, flag::AUTHOREDINERT, 3, 1),
            mk_node(3, 1, 0, 4, 1),
            mk_node(4, 1, 0, 0, 0),
            mk_node(5, 1, 0, 0, 0),
        ],
        entries: vec![Entry::new(1, 3, 1, 0, Presentation::Sheet as u32, 1, 0, 0)],
        ..Revision::default()
    };
    session.snapshot = Snapshot::default();
    session.snapshot.apply(&rev1).expect("apply whole rev1");
    session.encode_delta(&rev1, &[], false);
    assert!(session.sent_inert.contains(&2));
    assert!(session.sent_inert.contains(&4));
    assert!(session.sent_entry_nodes.contains(&3));

    // Replace inert parent 2 with non-inert gen 2 AND replace modal entry 3 with gen 2 in place
    // (`rev.removals` + `rev.nodes`), leaving children 4 and 5 untouched.
    let rev2 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 11,
            base: 10,
            whole: 0,
            roots: 1,
            ..Header::default()
        },
        children: vec![1, 4, 5],
        removals: vec![
            Removal::new(2 | (1u64 << 32), Table::Node as u32),
            Removal::new(3 | (1u64 << 32), Table::Node as u32),
        ],
        nodes: vec![mk_node(2, 2, 0, 1, 1), mk_node(3, 2, 0, 2, 1)],
        ..Revision::default()
    };
    session.snapshot.apply(&rev2).expect("apply in-place rev2");
    session.encode_delta(&rev2, &[], false);
    let after_replace = parse_geom_inert(&session.delta_buf);
    assert_eq!(
        after_replace.get(&4),
        Some(&false),
        "in-place non-inert parent replacement must clear untouched child 4"
    );
    assert!(!session.sent_inert.contains(&4));

    // Now set ancestor 1 inert=true: modal entry 3 and its child 5 must STILL escape inertness.
    let rev3 = Revision {
        header: Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 12,
            base: 11,
            whole: 0,
            roots: 1,
            ..Header::default()
        },
        children: vec![1, 2, 3],
        nodes: vec![mk_node(1, 1, flag::AUTHOREDINERT, 1, 2)],
        ..Revision::default()
    };
    session
        .snapshot
        .apply(&rev3)
        .expect("apply ancestor inert rev3");
    session.encode_delta(&rev3, &[], false);
    let after_root_inert = parse_geom_inert(&session.delta_buf);
    assert_eq!(after_root_inert.get(&2), Some(&true));
    assert_eq!(after_root_inert.get(&4), Some(&true));
    assert!(!session.sent_inert.contains(&3));
    assert!(!session.sent_inert.contains(&5));

    // 2. Deep 260-node chain (> 256) under an inert root propagates cleanly on both whole and
    //    incremental revisions without truncating the tail.
    let depth = 260u32;
    let mut children = Vec::with_capacity(depth as usize);
    let mut nodes = Vec::with_capacity(depth as usize);
    children.push(1); // root
    for id in 1..=depth {
        let (off, cnt) = if id < depth {
            let o = children.len() as u32;
            children.push(id + 1);
            (o, 1)
        } else {
            (0, 0)
        };
        let fl = if id == 1 { flag::AUTHOREDINERT } else { 0 };
        nodes.push(mk_node(id, 1, fl, off, cnt));
    }
    let deep_whole = Revision {
        header: Header {
            schema: SCHEMA,
            session: 2,
            generation: 1,
            revision: 1,
            base: 0,
            whole: 1,
            roots: 1,
            ..Header::default()
        },
        children,
        nodes,
        ..Revision::default()
    };
    session.snapshot = Snapshot::default();
    session
        .snapshot
        .apply(&deep_whole)
        .expect("apply 260-deep whole");
    session.encode_delta(&deep_whole, &[], false);
    let whole_inert = parse_geom_inert(&session.delta_buf);
    assert_eq!(
        whole_inert.get(&depth),
        Some(&true),
        "260th node must be inert on whole delta"
    );

    let deep_clear = Revision {
        header: Header {
            schema: SCHEMA,
            session: 2,
            generation: 1,
            revision: 2,
            base: 1,
            whole: 0,
            roots: 1,
            ..Header::default()
        },
        children: vec![1, 2],
        nodes: vec![mk_node(1, 1, 0, 1, 1)],
        ..Revision::default()
    };
    session
        .snapshot
        .apply(&deep_clear)
        .expect("apply 260-deep incremental clear");
    session.encode_delta(&deep_clear, &[], false);
    let inc_inert = parse_geom_inert(&session.delta_buf);
    assert_eq!(
        inc_inert.get(&depth),
        Some(&false),
        "260th node must clear inert on incremental delta"
    );
    assert!(session.sent_inert.is_empty());
}

#[cfg(exact_native)]
#[test]
fn named_motion_survives_snapshot_and_recovery() {
    let plan = contract::compile(r#"
component App:
  state h = 140
  action release(height: number, velocity: number):
    h = height
  action photo(x: number, y: number, scale: number, vx: number, vy: number, vs: number):
    h = 1
  action geometry(w: number, h1: number, w2: number, h2: number):
    h = w
  view:
    column width=300:
      column id="sheet" box-sizing="border-box" height=h:
        column heightDragFor="sheet" heightrelease=release height=24 touch-action="none"
      column width=260 height=135 overflow="hidden":
        column id="photo" width=230 height=110 box-sizing="border-box":
          column transformDragFor="photo" transformrelease=photo transformgeometry=geometry width=170 height=75
      column scale=1.25 transition="scale 150ms cubic-bezier(0.25, -1, 0.75, 2)" width=160 height=60
"#).unwrap().encode();
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session =
        Session::boot(&plan, 1, viewport, SafeAreaInsets::default(), FixedMeasure).unwrap();
    for _ in 0..2 {
        let bytes = session.take_delta().unwrap().to_vec();
        let rev = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let gen = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        assert_eq!(bytes[12], 1);
        let start = bytes
            .windows(4)
            .position(|w| w == b"MOTN")
            .expect("missing named motion projection");
        let section = &bytes[start + 4..];
        let count = u32::from_le_bytes(section[..4].try_into().unwrap()) as usize;
        let word =
            |row: &[u8], offset| u32::from_le_bytes(row[offset..offset + 4].try_into().unwrap());
        let mut rest = &section[4..];
        let rows: Vec<_> = (0..count)
            .map(|_| {
                let (row, next) = rest.split_at(if word(rest, 32) == 6 { 60 } else { 56 });
                rest = next;
                row
            })
            .collect();
        assert!(rows
            .iter()
            .any(|r| word(r, 4) == 12 && word(r, 8) == 1 && word(r, 12) == 1));
        assert!(rows.iter().any(|r| word(r, 4) == 24 && word(r, 8) == 1));
        let scale = rows
            .iter()
            .find(|r| word(r, 24) == 1.25f32.to_bits())
            .unwrap();
        assert_eq!(word(scale, 32), 6);
        assert_eq!(word(scale, 36), 0.15f32.to_bits());
        assert_eq!(
            [44, 48, 52, 56].map(|i| f32::from_bits(word(scale, i))),
            [0.25, -1., 0.75, 2.]
        );
        assert!(session.refuse_delta(session.in_flight_seq(), rev, gen));
    }
}

#[cfg(all(exact_dynamic_colours, exact_native, exact_scene_admission))]
#[test]
fn reparented_subtree_between_unchanged_scopes_invalidates_inherited_colours_and_accent_text() {
    use exact_scene::{
        ColourRole, ColourRoles, ColourScope, Kind, Node, Paint, Revision, ScopeAccent,
        ScopeScheme, Snapshot,
    };
    use std::collections::HashMap;

    // Build a synthetic scene:
    //   Root 1 -> ScopeA (2: light + accent #0A84FF) and ScopeB (3: dark + accent #FF3B30)
    //   Subtree 4 (light-dark Paint + AccentColor bg) starts under ScopeA (2) with children:
    //     5 (CanvasText + LinkText), 6 (AccentColorText),
    //     7 (fixed color-scheme="light" override, child 8 with CanvasText).
    let mut snap = Snapshot::default();
    let mut rev1 = Revision::default();
    rev1.header.schema = exact_scene::SCHEMA;
    rev1.header.session = 1;
    rev1.header.revision = 1;
    rev1.header.whole = 1;
    rev1.header.roots = 1;
    rev1.nodes = vec![
        Node {
            node: 1,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 1,
            children_count: 2,
            ..Default::default()
        },
        Node {
            node: 2,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 3,
            children_count: 1,
            ..Default::default()
        },
        Node {
            node: 3,
            generation: 1,
            kind: Kind::Box as u32,
            ..Default::default()
        },
        Node {
            node: 4,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 4,
            children_count: 3,
            ..Default::default()
        },
        Node {
            node: 5,
            generation: 1,
            kind: Kind::Text as u32,
            ..Default::default()
        },
        Node {
            node: 6,
            generation: 1,
            kind: Kind::Text as u32,
            ..Default::default()
        },
        Node {
            node: 7,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 7,
            children_count: 1,
            ..Default::default()
        },
        Node {
            node: 8,
            generation: 1,
            kind: Kind::Text as u32,
            ..Default::default()
        },
    ];
    rev1.children = vec![1, 2, 3, 4, 5, 6, 7, 8];
    rev1.scopes = vec![
        ColourScope {
            node: 2,
            scheme: ScopeScheme::Light as u32,
            accent: ScopeAccent::Rgba as u32,
            light: 0x0A84_FFFF,
            dark: 0x0A84_FFFF,
            ..Default::default()
        },
        ColourScope {
            node: 3,
            scheme: ScopeScheme::Dark as u32,
            accent: ScopeAccent::Rgba as u32,
            light: 0xFF3B_30FF,
            dark: 0xFF3B_30FF,
            ..Default::default()
        },
        ColourScope {
            node: 7,
            scheme: ScopeScheme::Light as u32,
            accent: ScopeAccent::Inherit as u32,
            light: 0,
            dark: 0,
            ..Default::default()
        },
    ];
    rev1.paints.push(Paint {
        node: 4,
        background_light: 0x1122_33FF,
        background_dark: 0xDDE0_EEFF,
        ..Default::default()
    });
    rev1.colour_roles = vec![
        ColourRoles {
            node: 4,
            background: ColourRole::AccentColor,
            ..Default::default()
        },
        ColourRoles {
            node: 5,
            text: ColourRole::LinkText,
            ..Default::default()
        },
        ColourRoles {
            node: 6,
            text: ColourRole::AccentColorText,
            ..Default::default()
        },
        ColourRoles {
            node: 8,
            text: ColourRole::CanvasText,
            ..Default::default()
        },
    ];
    snap.apply(&rev1).expect("initial apply");

    let mut sent_scopes = HashMap::new();
    let mut tracked = crate::dynamic_colours::DynamicColourState::default();
    for id in 1..=8 {
        crate::material::record_whole_scope(&snap, id, &mut sent_scopes);
        crate::dynamic_colours::record_whole_accent_text(&snap, id, &mut tracked);
    }
    assert_eq!(
        tracked.accent_text_nodes.get(&6).map(Vec::as_slice),
        Some(&[6, 4, 2, 1][..])
    );

    // Unrelated revision with zero paint/scope/topology changes exits O(0) with empty invalidations.
    let empty = Revision::default();
    assert!(crate::dynamic_colours::collect_role_invalidations(
        &snap,
        &empty,
        &[],
        &[],
        &mut tracked
    )
    .is_empty());

    // Move same-generation subtree 4 from ScopeA (2) to ScopeB (3) with ZERO scope/paint rows.
    let mut move_rev = Revision::default();
    move_rev.header.schema = exact_scene::SCHEMA;
    move_rev.header.session = 1;
    move_rev.header.base = 1;
    move_rev.header.revision = 2;
    move_rev.header.roots = 1;
    move_rev.nodes = vec![
        Node {
            node: 2,
            generation: 1,
            kind: Kind::Box as u32,
            ..Default::default()
        },
        Node {
            node: 3,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 1,
            children_count: 1,
            ..Default::default()
        },
        Node {
            node: 4,
            generation: 1,
            kind: Kind::Box as u32,
            children_offset: 2,
            children_count: 3,
            ..Default::default()
        },
    ];
    move_rev.children = vec![1, 4, 5, 6, 7];
    snap.apply(&move_rev).expect("reparent apply");

    let inv =
        crate::material::collect_scope_invalidations(&snap, &move_rev, &[4], &mut sent_scopes);
    // Inheriting nodes 4, 5, 6 invalidate for scheme; nested fixed-light override 7 (and child 8)
    // is pruned from scheme invalidations (`P1`), while accent-following nodes 4, 5, 6 invalidate.
    assert!(inv.scheme.contains(&4) && inv.scheme.contains(&5) && inv.scheme.contains(&6));
    assert!(!inv.scheme.contains(&7) && !inv.scheme.contains(&8));
    assert!(inv.accent.contains(&4) && inv.accent.contains(&5) && inv.accent.contains(&6));

    let role_inv = crate::dynamic_colours::collect_role_invalidations(
        &snap,
        &move_rev,
        &inv.scheme,
        &[4],
        &mut tracked,
    );
    assert!(role_inv.contains(&6));
    assert_eq!(
        tracked.accent_text_nodes.get(&6).map(Vec::as_slice),
        Some(&[6, 4, 3, 1][..])
    );

    // Verify full Session::encode_delta incremental output matches whole encoding after reparenting.
    let plan = contract::compile("component App\n  view\n    text \"Base\"\n")
        .unwrap()
        .encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut sess = Session::boot(&plan, 1, vp, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = sess.take_and_acknowledge_delta();
    sess.snapshot = Snapshot::default();
    sess.snapshot.apply(&rev1).unwrap();
    sess.encode_delta(&rev1, &[], true);
    let _ = sess.take_and_acknowledge_delta();

    sess.snapshot.apply(&move_rev).unwrap();
    sess.encode_delta(&move_rev, &[], false);
    let inc_bytes = sess.delta_buf.clone();
    // Node 4's paint must now resolve under ScopeB (accent #FF3B30 -> 0xFFFF3B30 ARGB), matching whole encode.
    sess.encode_delta(&move_rev, &[], true);
    let whole_bytes = sess.delta_buf.clone();
    assert!(
        inc_bytes
            .windows(4)
            .any(|w| w == 0xFFFF_3B30u32.to_le_bytes()),
        "incremental reparent delta must re-encode AccentColor under new ScopeB (#FF3B30)"
    );
    assert!(
        whole_bytes
            .windows(4)
            .any(|w| w == 0xFFFF_3B30u32.to_le_bytes()),
        "whole delta must encode AccentColor under ScopeB (#FF3B30)"
    );
}

#[test]
fn back_if_visit_drains_pre_queued_press_and_reports_back_verdict() {
    const ROUTE_APP: &str = r#"
routes nav:
  home "/"
  detail "/detail"
  extra "/extra"

component App:
  action goDetail:
    nav = push(nav, "/detail")
  action goExtra:
    nav = push(nav, "/extra")
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          button "Detail" testId="open-detail" press=goDetail
        if e.name == "detail":
          button "Extra" testId="open-extra" press=goExtra
        if e.name == "extra":
          text "Extra"
"#;
    let plan = contract::compile(ROUTE_APP).unwrap().encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut sess = Session::boot(&plan, 1, vp, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = sess.take_and_acknowledge_delta().expect("home delta");
    let open_detail = sess
        .test_ids
        .iter()
        .find_map(|(&id, name)| (name == "open-detail").then_some(id))
        .expect("open-detail");
    let detail_gen = sess.snapshot().item(open_detail).unwrap().node.generation;
    assert!(sess.press(sess.snapshot().header.revision, open_detail, detail_gen, 10));
    let _ = sess.take_and_acknowledge_delta().expect("detail delta");
    let detail_visit = sess.back_top_visit().expect("detail visit");
    let open_extra = sess
        .test_ids
        .iter()
        .find_map(|(&id, name)| (name == "open-extra").then_some(id))
        .expect("open-extra");
    assert_eq!(
        sess.engine_mut().post(Event::Press { node: open_extra }),
        Verdict::Queued
    );
    assert!(
        !sess.back_if_visit(detail_visit, 20),
        "pre-queued press pushing Extra must cause back_if_visit(detail) to drop and return false"
    );
    #[cfg(any(exact_back_fence, exact_dialogs))]
    {
        let extra_visit = sess.back_top_visit().expect("Extra must remain on top");
        assert_ne!(extra_visit, detail_visit);
    }
    #[cfg(not(any(exact_back_fence, exact_dialogs)))]
    {
        // Without exact_back_fence / exact_dialogs, post_back_fenced fails closed before draining.
        assert_eq!(sess.back_top_visit(), Some(detail_visit));
    }
}
