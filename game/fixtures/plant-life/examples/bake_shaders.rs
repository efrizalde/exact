//! Bakes and verifies Plant Life's native Metal (macOS/iOS) or Vulkan (Linux/Android)
//! shader bundle through `exact-game-bake` (LLP 1225.000 D2/D3).
#![forbid(unsafe_code)]

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    eprintln!("bake_shaders is only supported on macOS (Metal) and Linux (Vulkan)");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
const CONTRACT_PROBES: &[exact_game_bake::ProbeStep] = &[
    exact_game_bake::ProbeStep {
        frame: 1,
        post: "act",
    },
    exact_game_bake::ProbeStep {
        frame: 2,
        post: "water",
    },
    exact_game_bake::ProbeStep {
        frame: 3,
        post: "away 3600",
    },
    exact_game_bake::ProbeStep {
        frame: 4,
        post: "look 1",
    },
    exact_game_bake::ProbeStep {
        frame: 5,
        post: "look 2",
    },
    exact_game_bake::ProbeStep {
        frame: 6,
        post: "look 3",
    },
];

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn bake_assets(out: &std::path::Path) {
    use exact_game_asset::model_picture::Encoding;
    use exact_game_asset_bake::model_picture::bake_dual_family;

    let described = exact_game_core::authoring::describe::<
        exact_game_plant_life::Drawn,
        exact_game_plant_life::tuning::Tuning,
    >()
    .unwrap_or_else(|e| {
        eprintln!("plant-life authoring describe failed: {e}");
        std::process::exit(1);
    });
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let existing = fixture.join("assets");
    let (assets_dir, temp_dir) = if existing.join("art").is_dir() {
        (existing, None)
    } else {
        let dir =
            std::env::temp_dir().join(format!("plant-life-bake-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let run = std::process::Command::new("bun")
            .arg(fixture.join("art/art.mjs"))
            .arg(dir.join("art"))
            .output()
            .unwrap_or_else(|e| {
                eprintln!("plant-life art generator failed to start: {e}");
                std::process::exit(1);
            });
        if !run.status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            eprintln!(
                "plant-life art generator failed: {}",
                String::from_utf8_lossy(&run.stderr)
            );
            std::process::exit(1);
        }
        (dir.clone(), Some(dir))
    };
    let no_memo = assets_dir.join(".no-memo");
    let prepared = exact_game_asset_bake::prepare_dir(
        &assets_dir,
        &no_memo,
        described.assets.clone(),
        Vec::new(),
        described.hz,
        exact_game_asset_bake::Seeds::default(),
    );
    if let Some(dir) = temp_dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    let prepared = prepared.unwrap_or_else(|errs| {
        for e in errs {
            eprintln!("plant-life asset bake refused: {e}");
        }
        std::process::exit(1);
    });
    let (decoded, wire) = bake_dual_family(&prepared.baked).unwrap_or_else(|e| {
        eprintln!(
            "plant-life dual-family asset bundle failed: {}: {}",
            e.id, e.message
        );
        std::process::exit(1);
    });
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| {
                eprintln!("create {}: {e}", parent.display());
                std::process::exit(1);
            });
        }
    }
    let tmp = out.with_extension(format!("assets.tmp.{}", std::process::id()));
    std::fs::write(&tmp, &wire).unwrap_or_else(|e| {
        eprintln!("write {}: {e}", tmp.display());
        std::process::exit(1);
    });
    std::fs::rename(&tmp, out).unwrap_or_else(|e| {
        let _ = std::fs::remove_file(&tmp);
        eprintln!("rename {} -> {}: {e}", tmp.display(), out.display());
        std::process::exit(1);
    });
    let rgba = decoded.family_metrics(Encoding::Rgba8).unwrap_or_default();
    let astc = decoded
        .family_metrics(Encoding::Astc4x4)
        .unwrap_or_default();
    println!("bundle_bytes={}", wire.len());
    println!("rgba8_total_bytes={}", rgba.total_bytes);
    println!("rgba8_gpu_texture_bytes={}", rgba.gpu_texture_bytes);
    println!("astc4x4_total_bytes={}", astc.total_bytes);
    println!("astc4x4_gpu_texture_bytes={}", astc.gpu_texture_bytes);
    eprintln!(
        "baked plant-life dual-family assets -> {} ({} bytes; rgba8 gpu={} B, astc4x4 gpu={} B)",
        out.display(),
        wire.len(),
        rgba.gpu_texture_bytes,
        astc.gpu_texture_bytes
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn ambient_compute_decls(
    _caps: exact_gpu_device::Capabilities,
) -> Vec<exact_game_bake::ComputeShaderDecl> {
    let sel = exact_game_plant_life::indirect_ambient::ambient_cull_selection();
    vec![exact_game_bake::ComputeShaderDecl {
        name: sel.name,
        words: sel.words,
        wgsl: exact_game_plant_life::indirect_ambient::CULL_AMBIENT_WGSL.into(),
    }]
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn ambient_render_decls(
    _caps: exact_gpu_device::Capabilities,
) -> Vec<exact_game_bake::RenderShaderDecl> {
    let sel = exact_game_plant_life::indirect_ambient::ambient_mote_selection();
    vec![exact_game_bake::RenderShaderDecl {
        name: sel.name,
        words: sel.words,
        wgsl: exact_game_plant_life::indirect_ambient::AMBIENT_MOTE_WGSL.into(),
        layouts: vec![vec![
            exact_game_plant_life::indirect_ambient::ambient_mote_vertex_layout(),
        ]],
    }]
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn bake_contract(
    target_name: &str,
    out: &std::path::Path,
    meta: Option<&std::path::Path>,
    assets_path: Option<&std::path::Path>,
) {
    use exact_game_bake::{AssetBakeSpec, RendererKind};
    use exact_game_host::ViewFacts;
    use exact_game_plant_life::contract_hud::{
        contract_producers_with_assets, hosted_with_assets_for,
    };
    use exact_game_plant_life::Args;

    let target = exact_game_bake::TargetKind::parse(target_name).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let asset_bytes = assets_path.map(|p| {
        std::fs::read(p).unwrap_or_else(|e| {
            eprintln!("read asset bundle {} failed: {e}", p.display());
            std::process::exit(1);
        })
    });
    let producers = |r: &mut exact_game_render_core::Renderer, caps| {
        contract_producers_with_assets(asset_bytes.as_deref(), caps, r)
    };
    let make_world = |caps, eager| {
        hosted_with_assets_for(Args::default(), None, asset_bytes.as_deref(), caps, eager)
    };
    let spec = AssetBakeSpec {
        name: "plant-life",
        renderer: RendererKind::ForPost,
        producers: &producers,
        make_world: &make_world,
        view: ViewFacts {
            points: [390.0, 844.0],
            scale: 2.0,
            safe: [0.0; 4],
        },
        frames: 8,
        period_ns: 16_666_667,
        probes: CONTRACT_PROBES,
        compute_shaders: Some(ambient_compute_decls),
        render_shaders: Some(ambient_render_decls),
    };
    let report = exact_game_bake::bake_asset_spec(&spec, target).unwrap_or_else(|e| {
        eprintln!("plant-life shader bake failed: {e}");
        std::process::exit(1);
    });
    exact_game_bake::write_bundle(out, &report).unwrap_or_else(|e| {
        eprintln!("write shader bundle failed: {e}");
        std::process::exit(1);
    });
    if let Some(meta_path) = meta {
        exact_game_bake::write_meta(meta_path, &report).unwrap_or_else(|e| {
            eprintln!("write shader metadata failed: {e}");
            std::process::exit(1);
        });
    }
    println!("bundle_sha256={}", report.bundle_sha256_hex());
    println!("manifest_sha256={}", report.manifest_sha256_hex());
    eprintln!(
        "baked plant-life contract shaders ({}): {} key rows, {} modules ({} layouts) -> {} ({} bytes)",
        target.name(),
        report.key_rows,
        report.shader_count,
        report.layout_count,
        out.display(),
        report.bundle.len()
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn verify_contract(
    target_name: &str,
    path: &std::path::Path,
    assets_path: Option<&std::path::Path>,
) {
    use exact_game_bake::{AssetBakeSpec, RendererKind};
    use exact_game_host::ViewFacts;
    use exact_game_plant_life::contract_hud::{
        contract_producers_with_assets, hosted_with_assets_for,
    };
    use exact_game_plant_life::Args;

    let target = exact_game_bake::TargetKind::parse(target_name).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let bytes = std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("read shader bundle {} failed: {e}", path.display());
        std::process::exit(1);
    });
    let asset_bytes = assets_path.map(|p| {
        std::fs::read(p).unwrap_or_else(|e| {
            eprintln!("read asset bundle {} failed: {e}", p.display());
            std::process::exit(1);
        })
    });
    let producers = |r: &mut exact_game_render_core::Renderer, caps| {
        contract_producers_with_assets(asset_bytes.as_deref(), caps, r)
    };
    let make_world = |caps, eager| {
        hosted_with_assets_for(Args::default(), None, asset_bytes.as_deref(), caps, eager)
    };
    let spec = AssetBakeSpec {
        name: "plant-life",
        renderer: RendererKind::ForPost,
        producers: &producers,
        make_world: &make_world,
        view: ViewFacts {
            points: [390.0, 844.0],
            scale: 2.0,
            safe: [0.0; 4],
        },
        frames: 8,
        period_ns: 16_666_667,
        probes: CONTRACT_PROBES,
        compute_shaders: Some(ambient_compute_decls),
        render_shaders: Some(ambient_render_decls),
    };
    let report = exact_game_bake::verify_asset_bundle(&spec, &bytes, target).unwrap_or_else(|e| {
        eprintln!("verify shader bundle {} failed: {e}", path.display());
        std::process::exit(1);
    });
    eprintln!(
        "verified {} shader bundle {} ({}): {} key rows, {} shaders, {} layouts",
        report.world,
        path.display(),
        report.target.name(),
        report.key_rows,
        report.shader_count,
        report.layout_count
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--bake-assets") {
        let Some(out_raw) = args.get(2) else {
            eprintln!("usage: bake_shaders --bake-assets <out.assets>");
            std::process::exit(2);
        };
        bake_assets(std::path::Path::new(out_raw));
        return;
    }
    if args.get(1).map(String::as_str) == Some("--contract") {
        let Some(target_name) = args.get(2) else {
            eprintln!(
                "usage: bake_shaders --contract <target> <out> [--meta <path>] [--assets <path>]"
            );
            std::process::exit(2);
        };
        let Some(out_raw) = args.get(3) else {
            eprintln!(
                "usage: bake_shaders --contract <target> <out> [--meta <path>] [--assets <path>]"
            );
            std::process::exit(2);
        };
        let mut meta: Option<std::path::PathBuf> = None;
        let mut assets: Option<std::path::PathBuf> = None;
        let mut idx = 4;
        while idx < args.len() {
            match args[idx].as_str() {
                "--meta" => {
                    meta = Some(std::path::PathBuf::from(args.get(idx + 1).expect(
                        "usage: bake_shaders --contract <target> <out> [--meta <path>] [--assets <path>]",
                    )));
                    idx += 2;
                }
                "--assets" => {
                    assets = Some(std::path::PathBuf::from(args.get(idx + 1).expect(
                        "usage: bake_shaders --contract <target> <out> [--meta <path>] [--assets <path>]",
                    )));
                    idx += 2;
                }
                flag => {
                    eprintln!("unexpected argument `{flag}`");
                    std::process::exit(2);
                }
            }
        }
        bake_contract(
            target_name,
            std::path::Path::new(out_raw),
            meta.as_deref(),
            assets.as_deref(),
        );
        return;
    }
    if args.get(1).map(String::as_str) == Some("--verify-vulkan") {
        let Some(path) = args.get(2) else {
            eprintln!("usage: bake_shaders --verify-vulkan <bundle.shaders> [--assets <path>]");
            std::process::exit(2);
        };
        let assets = (args.get(3).map(String::as_str) == Some("--assets"))
            .then(|| std::path::PathBuf::from(args.get(4).expect("missing --assets <path>")));
        verify_contract("vulkan", std::path::Path::new(path), assets.as_deref());
        return;
    }
    if args.get(1).map(String::as_str) == Some("--verify") {
        let Some(target_name) = args.get(2) else {
            eprintln!("usage: bake_shaders --verify <target> <bundle.shaders> [--assets <path>]");
            std::process::exit(2);
        };
        let Some(path) = args.get(3) else {
            eprintln!("usage: bake_shaders --verify <target> <bundle.shaders> [--assets <path>]");
            std::process::exit(2);
        };
        let assets = (args.get(4).map(String::as_str) == Some("--assets"))
            .then(|| std::path::PathBuf::from(args.get(5).expect("missing --assets <path>")));
        verify_contract(target_name, std::path::Path::new(path), assets.as_deref());
        return;
    }
    use exact_game_bake::{write_bundle, ShaderCapture, TargetKind};
    use exact_game_core::{
        data, Inbound, InputEvent, InputKind, Player, Settings, Sim, Size, View, ViewId,
    };
    use exact_game_plant_life::drawn::{ViewStyle, VisualLook, STYLE};
    use exact_game_plant_life::window::{self, Windowed};
    use exact_game_plant_life::{Args, Command, COMMAND, IDENTITY, SEED};
    use exact_game_render_core::Renderer;
    use exact_gpu_device::{Handle, PresentTarget, SurfaceId};

    #[cfg(target_os = "macos")]
    let bake_target = TargetKind::MetalMacOs;
    #[cfg(target_os = "linux")]
    let bake_target = TargetKind::Vulkan;
    let mut capture = ShaderCapture::default();

    let art = exact_game_plant_life::art::baked(&window::baked())
        .expect("bake Plant Life art first (`sh game/fixtures/plant-life/scripts/art`)");
    let mut renderer = Renderer::for_post(bake_target.capabilities(), 1, 1);
    renderer
        .record_selections()
        .expect("shader selection recording");
    window::producers(&art, &mut renderer);

    let mut sim = Sim::new::<Windowed>(Args::default(), SEED, IDENTITY).expect("Windowed sim");
    let look_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("looks/picture.scene");
    let look_text = std::fs::read_to_string(&look_path).expect("looks/picture.scene");
    let description = exact_game_core::authoring::describe::<
        exact_game_plant_life::Drawn,
        exact_game_plant_life::tuning::Tuning,
    >()
    .expect("Plant Life's description");
    let digest = description.digest();
    let desc = exact_game_scene_text::Desc::read(&description.export()).expect("the description");
    let verdict = exact_game_scene_text::check(&desc, &[("picture.scene".into(), look_text)]);
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
    let part = exact_game_scene_text::look_part(&desc, &verdict).expect("the look part");
    let rows = exact_game_core::LookPart::decode(&exact_game_core::data::encode(&part))
        .unwrap()
        .read::<exact_game_plant_life::tuning::Tuning>(digest)
        .expect("the saved look rows");
    sim.lend_look_rows(std::rc::Rc::new(rows));

    let size = Size {
        width: 1024.0,
        height: 640.0,
    };
    let mut view = View::new(ViewId(0), size, 1.0).lit();
    let mut record_frame = |renderer: &mut Renderer, sim: &mut Sim, view: &mut View| {
        let target = PresentTarget::Surface {
            surface: SurfaceId(0),
            texture: Handle::new(0, 1),
        };
        renderer.advance(sim, &mut [view], 1, &Settings::default());
        let frame = renderer.frame(sim, view, 1.0, target);
        capture
            .scan_frame("plant-life", &frame)
            .expect("capture plant-life");
    };

    let send_cmd = |sim: &mut Sim, cmd: Command| {
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: COMMAND.into(),
                payload: data::encode(&cmd),
            }),
        })
        .unwrap();
    };
    let send_style = |sim: &mut Sim, style: ViewStyle| {
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: STYLE.into(),
                payload: data::encode(&style),
            }),
        })
        .unwrap();
    };
    let tap = |sim: &mut Sim, action: &str| {
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Pressed(action.into()),
        })
        .unwrap();
    };

    // Frame 1: Daytime ArtPass + planting burst particles (Alpha) + HUD bars
    send_cmd(&mut sim, Command::Act);
    record_frame(&mut renderer, &mut sim, &mut view);

    // Frame 2: Watering particles (Alpha droplet) + HUD Shop overlay open
    send_cmd(&mut sim, Command::Water);
    tap(&mut sim, "shop");
    record_frame(&mut renderer, &mut sim, &mut view);

    // Frame 3: Grow to ripe + Harvest burst particles (Additive sparkle)
    send_cmd(&mut sim, Command::Away(60 * 30));
    record_frame(&mut renderer, &mut sim, &mut view);
    send_cmd(&mut sim, Command::Act);
    record_frame(&mut renderer, &mut sim, &mut view);

    // Frame 4: Nighttime (clustered Lamp point lights + firefly stream) + Storybook (Outline)
    send_cmd(&mut sim, Command::Away(450 * 30));
    send_style(
        &mut sim,
        ViewStyle {
            look: VisualLook::Storybook as u8,
            closeup: false,
        },
    );
    record_frame(&mut renderer, &mut sim, &mut view);

    // Frame 5: Golden hour + Storm rain streaks
    send_cmd(&mut sim, Command::Away(5_400 * 30));
    send_style(
        &mut sim,
        ViewStyle {
            look: VisualLook::GoldenHour as u8,
            closeup: false,
        },
    );
    record_frame(&mut renderer, &mut sim, &mut view);

    let report = capture
        .bake("plant-life", &renderer, bake_target)
        .expect("bake plant-life");
    let out =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/art/plant-life.shaders");
    write_bundle(&out, &report).expect("write plant-life.shaders");
    eprintln!(
        "baked {} shader modules ({} pipeline layouts) -> {} ({} bytes)",
        report.shader_count,
        report.layout_count,
        out.display(),
        report.bundle.len()
    );
}
