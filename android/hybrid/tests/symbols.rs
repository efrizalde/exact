//! End-to-end Android HWUI symbol publication, Material/template path resolution,
//! tint forwarding, and W1 seam seed (`LLP 1224.000` D2).

#![cfg(all(exact_native, exact_typography, exact_canvas_images))]

#[cfg(exact_dynamic_colours)]
use exact_android::{FixedMeasure, Session};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
#[cfg(exact_dynamic_colours)]
use exact_engine_api::SafeAreaInsets;
use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
#[cfg(exact_dynamic_colours)]
use exact_scene::Kind;
use exact_scene::{ImageSource, Snapshot};
use std::path::Path;

struct FixedStyled;
impl StyledPlatform for FixedStyled {
    fn measure(&self, _measurement: &Measurement<'_>) -> Metrics {
        Metrics {
            width: 40.0,
            height: 18.0,
            baseline: 14.0,
        }
    }
}

#[cfg(exact_dynamic_colours)]
struct DecodedImage {
    url: String,
    tint_argb: u32,
}

#[cfg(exact_dynamic_colours)]
fn decode_images_from_delta(buf: &[u8]) -> Vec<DecodedImage> {
    let mut off = 0usize;
    let read_u8 = |off: &mut usize| -> u8 {
        let v = buf[*off];
        *off += 1;
        v
    };
    let read_u16 = |off: &mut usize| -> u16 {
        let v = u16::from_le_bytes(buf[*off..*off + 2].try_into().unwrap());
        *off += 2;
        v
    };
    let read_u32 = |off: &mut usize| -> u32 {
        let v = u32::from_le_bytes(buf[*off..*off + 4].try_into().unwrap());
        *off += 4;
        v
    };
    let read_u64 = |off: &mut usize| -> u64 {
        let v = u64::from_le_bytes(buf[*off..*off + 8].try_into().unwrap());
        *off += 8;
        v
    };
    let read_f32 = |off: &mut usize| -> f32 {
        let v = f32::from_le_bytes(buf[*off..*off + 4].try_into().unwrap());
        *off += 4;
        v
    };
    let read_str = |off: &mut usize| -> String {
        let len = read_u32(off) as usize;
        let s = std::str::from_utf8(&buf[*off..*off + len])
            .unwrap()
            .to_string();
        *off += len;
        s
    };

    let _rev = read_u64(&mut off);
    let _gen = read_u32(&mut off);
    let _whole = read_u8(&mut off);
    let roots = read_u32(&mut off);
    off += roots as usize * 4;
    let removed = read_u32(&mut off);
    off += removed as usize * 4;
    let renewed = read_u32(&mut off);
    off += renewed as usize * 4;

    let count = read_u32(&mut off);
    let mut images = Vec::new();
    for _ in 0..count {
        let _id = read_u32(&mut off);
        let mask = read_u8(&mut off);
        let mut kind = 0u8;
        let mut tint_argb = 0u32;
        let mut image_url = String::new();
        if mask & 1 != 0 {
            let _ngen = read_u32(&mut off);
            kind = read_u8(&mut off);
            let _role = read_u8(&mut off);
            let _flags = read_u32(&mut off);
            let _parent = read_u32(&mut off);
            for _ in 0..4 {
                let _ = read_f32(&mut off);
            }
            let _inert = read_u8(&mut off);
        }
        if mask & 2 != 0 {
            let _bg = read_u32(&mut off);
            for _ in 0..4 {
                let _ = read_f32(&mut off);
            }
            for _ in 0..4 {
                let _ = read_u32(&mut off);
            }
            for _ in 0..4 {
                let _ = read_f32(&mut off);
            }
        }
        if mask & 4 != 0 {
            tint_argb = read_u32(&mut off);
            let _fs = read_f32(&mut off);
            let _fw = read_u16(&mut off);
            let _lh = read_f32(&mut off);
            let _align = read_u8(&mut off);
            let _tab = read_u8(&mut off);
            let _opacity = read_f32(&mut off);
            let _fit = read_u8(&mut off);
            let _family = read_u16(&mut off);
        }
        if mask & 8 != 0 {
            let _has = read_u8(&mut off);
            for _ in 0..4 {
                let _ = read_f32(&mut off);
            }
        }
        if mask & 16 != 0 {
            for _ in 0..4 {
                let _ = read_f32(&mut off);
            }
        }
        if mask & 32 != 0 {
            let n = read_u32(&mut off);
            off += n as usize * 4;
        }
        if mask & 64 != 0 {
            let _text = read_str(&mut off);
        }
        if mask & 128 != 0 {
            let _label = read_str(&mut off);
            let _test_id = read_str(&mut off);
            image_url = read_str(&mut off);
            let _placeholder = read_str(&mut off);
            let has_hints = read_u8(&mut off);
            if matches!(has_hints, 1..=3) {
                let _packed = read_u32(&mut off);
                let _color = read_u32(&mut off);
                if has_hints == 3 {
                    off += 16;
                }
            } else {
                assert_eq!(has_hints, 0, "unexpected field_hints tag {has_hints}");
            }
        }
        if kind == Kind::Image as u8 {
            images.push(DecodedImage {
                url: image_url,
                tint_argb,
            });
        }
    }
    images
}

#[cfg(exact_dynamic_colours)]
#[test]
fn plant_life_symbols_and_forma_icons_encode_to_tinted_android_vectors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let plan = contract::compile_path(&root.join("apps/plant-life/app.contract"))
        .expect("compile apps/plant-life with app.forma icons");
    let bytes = plan.encode();

    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session = Session::boot(&bytes, 1, viewport, SafeAreaInsets::default(), FixedMeasure)
        .expect("boot plant-life hybrid session");
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    let images = decode_images_from_delta(&delta);
    assert!(
        images.len() >= 8,
        "expected at least 8 plant-life HUD image nodes, got {}",
        images.len()
    );
    for (idx, img) in images.iter().enumerate() {
        assert!(
            img.url.starts_with(exact_android::symbols::VECTOR_PREFIX),
            "image #{idx} did not encode to exact-vec: payload (got {:?})",
            img.url
        );
        assert!(
            img.url.contains('M'),
            "image #{idx} encoded vector missing Move segment: {:?}",
            img.url
        );
        assert_ne!(
            img.tint_argb, 0,
            "image #{idx} lost its authored tint color"
        );
    }
    let tints: Vec<u32> = images.iter().map(|i| i.tint_argb).collect();
    assert!(
        tints.contains(&0xFFF5CB5C),
        "missing gold coin tint in {tints:#x?}"
    );
    assert!(
        tints.contains(&0xFF8EE09C),
        "missing leaf green tint in {tints:#x?}"
    );
    assert!(
        tints.contains(&0xFF7CC4FA),
        "missing water blue tint in {tints:#x?}"
    );
}

#[test]
fn seeded_apple_mode_collapses_forma_icon_while_portable_mode_preserves_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let plan = contract::compile_path(&root.join("apps/plant-life/app.contract"))
        .expect("compile apps/plant-life");
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };

    let mut apple_engine = CoreEngine::new(
        plan.clone(),
        1,
        HostInputs {
            viewport,
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        },
    )
    .expect("boot apple-default CoreEngine");
    let _ = apple_engine.open("/").expect("open apple-default");
    let apple_rev = apple_engine
        .take_revision()
        .expect("take apple-default revision")
        .expect("initial apple-default revision");
    let mut apple_snap = Snapshot::default();
    apple_snap.apply(&apple_rev).expect("apply apple revision");
    let apple_sources: Vec<String> = apple_rev
        .images
        .iter()
        .filter(|r| r.kind == 2)
        .filter_map(|r| {
            apple_snap
                .row::<ImageSource>(r.node)
                .map(|(_, s)| s.clone())
        })
        .collect();
    assert!(
        apple_sources.iter().any(|s| s == "dollarsign.circle.fill"),
        "Apple default publication must preserve SF Symbol name dollarsign.circle.fill, got {apple_sources:?}"
    );
    assert!(
        exact_android::symbols::encode_symbol("dollarsign.circle.fill").is_none(),
        "seeded collapsed SF name without portable_symbols must fail Android encoding"
    );

    let mut android_engine = CoreEngine::new(
        plan,
        2,
        HostInputs {
            viewport,
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        },
    )
    .expect("boot portable CoreEngine");
    android_engine.set_portable_symbols(true);
    let _ = android_engine.open("/").expect("open portable");
    let android_rev = android_engine
        .take_revision()
        .expect("take portable revision")
        .expect("initial portable revision");
    let mut android_snap = Snapshot::default();
    android_snap
        .apply(&android_rev)
        .expect("apply portable revision");
    let portable_sources: Vec<String> = android_rev
        .images
        .iter()
        .filter(|r| r.kind == 2)
        .filter_map(|r| {
            android_snap
                .row::<ImageSource>(r.node)
                .map(|(_, s)| s.clone())
        })
        .collect();
    let coin_token = portable_sources
        .iter()
        .find(|s| s.starts_with("icon|dollarsign.circle.fill|"))
        .expect("portable publication must preserve icon|dollarsign.circle.fill|... token");
    let encoded = exact_android::symbols::encode_symbol(coin_token)
        .expect("Android encoder must resolve portable icon token");
    assert!(encoded.starts_with("exact-vec:0,0,24,24,3:"));
}

#[test]
fn history_draws_from_a_literal_and_a_bound_source() {
    let plan = contract::compile(
        r#"component App:
  state icon = "symbol:history"
  view:
    column:
      image "symbol:history"
      image icon
"#,
    )
    .unwrap();
    for (portable, expected) in [(false, "clock.arrow.circlepath"), (true, "history")] {
        let host = HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 16.,
            },
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(plan.clone(), 1, host).unwrap();
        engine.set_portable_symbols(portable);
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let mut scene = Snapshot::default();
        scene.apply(&revision).unwrap();
        assert_eq!(revision.images.len(), 2);
        for image in &revision.images {
            assert_eq!(image.kind, 2);
            let (_, name) = scene.row::<ImageSource>(image.node).unwrap();
            assert_eq!(name, expected);
            if portable {
                assert!(exact_android::symbols::encode_symbol(name).is_some());
            }
        }
    }
}
