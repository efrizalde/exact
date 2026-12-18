//! Hostless unit and W1 seeded failure tests for `hybrid_verify` (`LLP 1224.000` D3).

use crate::hybrid_verify::{
    check_cleartext, check_platform_needed, no_naga_symbols, no_wgsl_payload, normalize_package,
    resolve_expectations, verify_hybrid_with, HybridExpectation, HybridTools, HybridVerifyOptions,
};
use crate::tests::elf;
use crate::world_table::WorldPackage;
use crate::{Result, PAGE, TARGET_SDK};
use std::path::Path;

pub(crate) struct MockTools {
    pub(crate) badge: String,
    pub(crate) tree: String,
    pub(crate) android_needed: String,
    pub(crate) android_exports: String,
    pub(crate) surface_needed: String,
    pub(crate) android_dynamic_symbols: Option<String>,
    pub(crate) android_symbols: String,
    pub(crate) surface_symbols: String,
    pub(crate) inspect_err: Option<String>,
    pub(crate) shader_err: Option<String>,
}

impl MockTools {
    pub(crate) fn plain(package: &str, cleartext: bool) -> Self {
        Self::new(package, 29, cleartext, false)
    }

    pub(crate) fn with_android_exports(mut self, exports: &str) -> Self {
        self.android_exports = exports.into();
        self
    }

    pub(crate) fn world(package: &str, cleartext: bool) -> Self {
        Self::new(package, 33, cleartext, false)
    }

    fn new(package: &str, min_sdk: u32, cleartext: bool, debuggable: bool) -> Self {
        let mut badge = format!(
            "package: name='{package}' versionCode='1'\nminSdkVersion:'{min_sdk}'\ntargetSdkVersion:'{TARGET_SDK}'\nlaunchable-activity: name='exact.android.ExactActivity'\n"
        );
        if debuggable {
            badge.push_str("application-debuggable\n");
        }
        let clear = if cleartext {
            "        A: http://schemas.android.com/apk/res/android:usesCleartextTraffic(0x010104ec)=true\n"
        } else {
            ""
        };
        let tree = format!(
            "N: android=http://schemas.android.com/apk/res/android (line=1)\n  E: manifest (line=1)\n      E: application (line=2)\n        A: http://schemas.android.com/apk/res/android:extractNativeLibs(0x010104ea)=false\n{clear}"
        );
        Self {
            badge,
            tree,
            android_needed: " 0x0000000000000001 (NEEDED) Shared library: [libc.so]\n 0x0000000000000001 (NEEDED) Shared library: [libm.so]\n".into(),
            android_exports: "Java_exact_android_Native_sessionCreate T 00001000 00000010\n".into(),
            surface_needed: " 0x0000000000000001 (NEEDED) Shared library: [libandroid.so]\n 0x0000000000000001 (NEEDED) Shared library: [libdl.so]\n 0x0000000000000001 (NEEDED) Shared library: [libc.so]\n".into(),
            android_dynamic_symbols: None,
            android_symbols: "0000000000001000 T Java_exact_android_Native_sessionCreate\n".into(),
            surface_symbols: "0000000000001000 T JNI_OnLoad\n0000000000002000 t exact_game_core::development::delivery\n0000000000002100 t exact_game_core::development::reserved\n".into(),
            inspect_err: None,
            shader_err: None,
        }
    }
}

impl HybridTools for MockTools {
    fn inspect(&self) -> Result<(String, String)> {
        if let Some(err) = &self.inspect_err {
            return Err(err.clone());
        }
        Ok((self.badge.clone(), self.tree.clone()))
    }

    fn needed(&self, entry_name: &str, _library: &[u8]) -> Result<String> {
        if entry_name.contains("surface") {
            Ok(self.surface_needed.clone())
        } else {
            Ok(self.android_needed.clone())
        }
    }

    fn exported(&self, _entry_name: &str, _library: &[u8]) -> Result<String> {
        Ok(self.android_exports.clone())
    }

    fn dynamic_symbols(&self, _entry_name: &str, _library: &[u8]) -> Result<String> {
        Ok(self
            .android_dynamic_symbols
            .clone()
            .unwrap_or_else(|| self.android_symbols.clone()))
    }

    fn unstripped_symbols(&self, label: &str, _path: &Path) -> Result<String> {
        if label.contains("surface") {
            Ok(self.surface_symbols.clone())
        } else {
            Ok(self.android_symbols.clone())
        }
    }

    fn verify_shader_bundle(
        &self,
        _world: &WorldPackage,
        _entry_name: &str,
        _bytes: &[u8],
        _assets: Option<(&str, &[u8])>,
    ) -> Result<()> {
        if let Some(err) = &self.shader_err {
            return Err(err.clone());
        }
        Ok(())
    }
}

const PLANT_ASSETS: &[u8] = b"EXASBND1\x01data";

fn plant_life_expectation() -> HybridExpectation {
    resolve_expectations(&HybridVerifyOptions {
        world_override: Some(Some("plant-life".into())),
        package_override: Some("org.exact3.plant_life".into()),
        ..Default::default()
    })
    .unwrap()
}

pub(crate) fn minimal_dex(class_descriptor: &str) -> Vec<u8> {
    let mut dex = vec![0u8; 256];
    dex[..8].copy_from_slice(b"dex\n039\0");
    // Declared file_size, header_size (0x70), and little-endian tag.
    dex[0x20..0x24].copy_from_slice(&256u32.to_le_bytes());
    dex[0x24..0x28].copy_from_slice(&0x70u32.to_le_bytes());
    dex[0x28..0x2c].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    // string_ids: 1 entry at 0x70
    dex[0x38..0x3c].copy_from_slice(&1u32.to_le_bytes());
    dex[0x3c..0x40].copy_from_slice(&0x70u32.to_le_bytes());
    // type_ids: 1 entry at 0x74 pointing to string 0
    dex[0x40..0x44].copy_from_slice(&1u32.to_le_bytes());
    dex[0x44..0x48].copy_from_slice(&0x74u32.to_le_bytes());
    // class_defs: 1 entry at 0x80 (32 bytes) with class_idx = 0
    dex[0x60..0x64].copy_from_slice(&1u32.to_le_bytes());
    dex[0x64..0x68].copy_from_slice(&0x80u32.to_le_bytes());
    // string_data at 0xa0
    dex[0x70..0x74].copy_from_slice(&0xa0u32.to_le_bytes());
    dex[0x74..0x78].copy_from_slice(&0u32.to_le_bytes());
    let mut at = 0xa0;
    dex[at] = class_descriptor.len() as u8;
    at += 1;
    dex[at..at + class_descriptor.len()].copy_from_slice(class_descriptor.as_bytes());
    dex[at + class_descriptor.len()] = 0;
    dex
}

pub(crate) fn valid_shader_bundle() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"EXGSKEY1");
    out.extend_from_slice(&1u32.to_le_bytes()); // 1 row
    out.extend_from_slice(&4u32.to_le_bytes()); // name len
    out.extend_from_slice(b"main");
    out.extend_from_slice(&0u32.to_le_bytes()); // 0 extra words
    out.extend_from_slice(&[0u8; 40]); // 40-byte key digest/meta
    out.extend_from_slice(b"EXVKMNF1");
    out.extend_from_slice(&3u64.to_le_bytes()); // abi len
    out.extend_from_slice(b"vk1");
    out.extend_from_slice(&1u64.to_le_bytes()); // 1 entry
    out.extend_from_slice(&0x0723_0203u32.to_le_bytes()); // payload
    out
}

pub(crate) fn build_zip(entries: &[(&str, &[u8], u16)], signed: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut records = Vec::new();
    for &(name, data, method) in entries {
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        let mut central = Vec::new();
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0u8; 8]);
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        records.push(central);
    }
    if signed {
        let block_size = 32u64;
        out.extend_from_slice(&block_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&block_size.to_le_bytes());
        out.extend_from_slice(b"APK Sig Block 42");
    }
    let cd_offset = out.len() as u32;
    let cd_start = out.len();
    for rec in &records {
        out.extend_from_slice(rec);
    }
    let cd_size = (out.len() - cd_start) as u32;
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub(crate) fn compile_android_plan_bytes(source: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"com.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    match contract::compile_path_ported_for_target(&entry, "android").unwrap() {
        contract::PortCompiled::Ordinary(plan, _) => plan.encode(),
        contract::PortCompiled::Collection(_) => panic!("expected ordinary plan"),
    }
}

pub(crate) fn minimal_plan_bytes() -> &'static [u8] {
    static PLAN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PLAN.get_or_init(|| {
        compile_android_plan_bytes("component App:\n  view:\n    main:\n      text(\"Hello\")\n")
    })
    .as_slice()
}

#[test]
fn hybrid_verify_accepts_plain_and_asset_backed_world_apks() {
    let so = elf(PAGE);
    let dex_plain = minimal_dex("Lexact/android/ExactActivity;");
    let plain_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let opts = HybridVerifyOptions {
        unstripped_android: Some("android.so".into()),
        ..Default::default()
    };
    let exp = HybridExpectation {
        package: "com.exact.hello".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let sizes = verify_hybrid_with(
        &plain_apk,
        &opts,
        &exp,
        &MockTools::plain("com.exact.hello", false),
    )
    .expect("valid 5-entry plain hybrid APK must pass");
    assert_eq!(sizes.surface_library, 0);
    assert_eq!(sizes.shaders, 0);
    assert_eq!(sizes.android_library, so.len() as u64);

    let dex_world = minimal_dex("Ldev/exact/shell/ExactWorldSurface;");
    let bundle = valid_shader_bundle();
    let world_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_world, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/world.name", b"plant-life", 0),
            ("assets/plant-life.shaders", &bundle, 0),
            ("assets/plant-life.assets", PLANT_ASSETS, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("lib/arm64-v8a/libexact_surface.so", &so, 0),
        ],
        true,
    );
    let opts_world = HybridVerifyOptions {
        unstripped_android: Some("android.so".into()),
        unstripped_surface: Some("surface.so".into()),
        ..Default::default()
    };
    let exp_world = plant_life_expectation();
    let sizes_w = verify_hybrid_with(
        &world_apk,
        &opts_world,
        &exp_world,
        &MockTools::world("org.exact3.plant_life", false),
    )
    .expect("valid 9-entry plant-life APK must pass");
    assert_eq!(sizes_w.surface_library, so.len() as u64);
    assert_eq!(sizes_w.shaders, (bundle.len() + PLANT_ASSETS.len()) as u64);
}

#[test]
fn hybrid_verify_app_json_normalizes_hyphens_and_respects_package_override() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"org.exact3.plant-life","name":"Plant Life"},"worlds":{"world":"exact-game-plant-life"}}"#,
    )
    .unwrap();
    let exp = resolve_expectations(&HybridVerifyOptions {
        app_dir: Some(dir.path().to_path_buf()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(exp.package, "org.exact3.plant_life");
    assert_eq!(exp.world.as_ref().unwrap().spec.stem, "plant-life");
    assert_eq!(exp.min_sdk, 33);

    // Explicit --package overrides package only, preserving app.json world detection.
    let exp_override = resolve_expectations(&HybridVerifyOptions {
        app_dir: Some(dir.path().to_path_buf()),
        package_override: Some("com.custom.plant-demo".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(exp_override.package, "com.custom.plant_demo");
    assert_eq!(exp_override.world, exp.world);

    assert_eq!(
        normalize_package("org.exact3.plant-life").unwrap(),
        "org.exact3.plant_life"
    );
}

#[test]
fn seeded_hybrid_verify_refuses_every_packaging_p9_and_release_violation() {
    let so = elf(PAGE);
    let bad_align_so = elf(4096);
    let mut wgsl_so = elf(PAGE);
    wgsl_so.extend_from_slice(b"@vertex fn vs_main() {}");
    let dex_plain = minimal_dex("Lexact/android/ExactActivity;");
    let dex_world = minimal_dex("Ldev/exact/shell/ExactWorldSurface;");
    let bundle = valid_shader_bundle();

    let plain_exp = HybridExpectation {
        package: "com.exact.hello".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let world_exp = plant_life_expectation();

    // 1. Compressed .so (method 8) refused.
    let compressed = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 8),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &compressed,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false)
    )
    .is_err());

    // 2. 4 KiB PT_LOAD alignment refused.
    let unaligned = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &bad_align_so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &unaligned,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false)
    )
    .is_err());

    // 3. Leaked libexact_surface.so in non-world APK refused (P9).
    let leaked_so = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("lib/arm64-v8a/libexact_surface.so", &so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &leaked_so,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false)
    )
    .is_err());

    // 4. Leaked ExactWorldSurface class in non-world DEX refused (P9).
    let leaked_dex = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_world, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &leaked_dex,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false)
    )
    .is_err());

    // 4b. Leaked ExactWorldGlyphs class in non-world DEX refused (P9).
    let dex_glyphs = minimal_dex("Ldev/exact/shell/ExactWorldGlyphs;");
    let leaked_glyphs_dex = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_glyphs, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &leaked_glyphs_dex,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false)
    )
    .is_err());

    // 5. Stripped WGSL payload in libexact_surface.so refused.
    let wgsl_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_world, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/world.name", b"plant-life", 0),
            ("assets/plant-life.shaders", &bundle, 0),
            ("assets/plant-life.assets", PLANT_ASSETS, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("lib/arm64-v8a/libexact_surface.so", &wgsl_so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &wgsl_apk,
        &HybridVerifyOptions::default(),
        &world_exp,
        &MockTools::world("org.exact3.plant_life", false)
    )
    .is_err());
    assert!(no_wgsl_payload(&wgsl_so).is_err());

    // 5b. Compute-only raw WGSL markers in libexact_surface.so are refused (LLP 1232.002 D2).
    let mut compute_so = so.clone();
    compute_so.extend_from_slice(b"@compute fn kernel_main() {}");
    let err = no_wgsl_payload(&compute_so).unwrap_err();
    assert!(err.contains("@compute"), "{err}");

    let mut workgroup_so = so.clone();
    workgroup_so.extend_from_slice(b"@workgroup_size(64) fn k() {}");
    let err = no_wgsl_payload(&workgroup_so).unwrap_err();
    assert!(err.contains("@workgroup_size"), "{err}");

    // 6. Pre-strip naga::, 4naga (mangled), libnaga, and empty symbol tables refused.
    assert!(no_naga_symbols("000 T naga::front::wgsl::parse_str\n").is_err());
    assert!(no_naga_symbols("000 T _ZN4naga5front4wgsl9parse_str17h1234E\n").is_err());
    assert!(no_naga_symbols("000 T libnaga_entry\n").is_err());
    assert!(no_naga_symbols("").is_err());

    // 7. Non-platform NEEDED library refused.
    assert!(check_platform_needed(
        "libexact_android.so",
        "0x1 (NEEDED) Shared library: [libc++_shared.so]\n"
    )
    .is_err());

    // 8. Default cleartext traffic refused unless allow_cleartext is true.
    let clear_tools = MockTools::plain("com.exact.hello", true);
    let valid_plain = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    assert!(verify_hybrid_with(
        &valid_plain,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &clear_tools
    )
    .is_err());
    let mut allow_exp = plain_exp.clone();
    allow_exp.allow_cleartext = true;
    assert!(verify_hybrid_with(
        &valid_plain,
        &HybridVerifyOptions::default(),
        &allow_exp,
        &clear_tools
    )
    .is_ok());
    assert!(check_cleartext(&clear_tools.tree, false).is_err());

    // 8b. The local-dev origin rewrite is refused in a release APK and admitted only with
    // allow_cleartext.
    let with_origin = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            (
                "assets/exact-origin.txt",
                b"https://notes.example\nhttp://127.0.0.1:8790\n",
                0,
            ),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let plain_tools = MockTools::plain("com.exact.hello", false);
    let err = verify_hybrid_with(
        &with_origin,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &plain_tools,
    )
    .unwrap_err();
    assert!(err.contains("exact-origin.txt"), "unexpected: {err}");
    assert!(verify_hybrid_with(
        &with_origin,
        &HybridVerifyOptions::default(),
        &allow_exp,
        &clear_tools
    )
    .is_ok());

    // 9. Corrupt cryptographic signature refused even behind valid ZIP signature block framing.
    let mut bad_sig_tools = MockTools::plain("com.exact.hello", false);
    bad_sig_tools.inspect_err = Some("apksigner verify failed: digest mismatch".into());
    assert!(verify_hybrid_with(
        &valid_plain,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &bad_sig_tools
    )
    .is_err());

    // 10. Corrupt SPIR-V payload behind valid EXGSKEY1/EXVKMNF1 framing refused.
    let valid_world = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_world, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/world.name", b"plant-life", 0),
            ("assets/plant-life.shaders", &bundle, 0),
            ("assets/plant-life.assets", PLANT_ASSETS, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("lib/arm64-v8a/libexact_surface.so", &so, 0),
        ],
        true,
    );
    let mut bad_spv_tools = MockTools::world("org.exact3.plant_life", false);
    bad_spv_tools.shader_err = Some("spirv-val rejected corrupt module".into());
    let error = verify_hybrid_with(
        &valid_world,
        &HybridVerifyOptions::default(),
        &world_exp,
        &bad_spv_tools,
    )
    .unwrap_err();
    assert!(
        error.contains("exact-game-plant-life") && error.contains("spirv-val"),
        "{error}"
    );

    // 10b. Compressed classes.dex refused (must be stored uncompressed).
    let deflated_dex_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_plain, 8),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &deflated_dex_apk,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false),
    )
    .unwrap_err();
    assert!(err.contains("stored uncompressed"), "unexpected: {err}");

    // 10c. Compressed shader bundle refused (must be stored uncompressed).
    let deflated_shader_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex_world, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/world.name", b"plant-life", 0),
            ("assets/plant-life.shaders", &bundle, 8),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("lib/arm64-v8a/libexact_surface.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &deflated_shader_apk,
        &HybridVerifyOptions::default(),
        &world_exp,
        &MockTools::world("org.exact3.plant_life", false),
    )
    .unwrap_err();
    assert!(err.contains("stored uncompressed"), "unexpected: {err}");

    // 10d. Surface development-only command symbol refused (only delivery guards allowed).
    let mut bad_dev_surface = MockTools::world("org.exact3.plant_life", false);
    bad_dev_surface
        .surface_symbols
        .push_str("0000000000003000 t exact_game_core::development::event\n");
    assert!(verify_hybrid_with(
        &valid_world,
        &HybridVerifyOptions {
            unstripped_android: Some("a.so".into()),
            unstripped_surface: Some("s.so".into()),
            ..Default::default()
        },
        &world_exp,
        &bad_dev_surface
    )
    .is_err());

    // 11. Debuggable manifest refused.
    let debug_tools = MockTools::new("com.exact.hello", 29, false, true);
    assert!(verify_hybrid_with(
        &valid_plain,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &debug_tools
    )
    .is_err());
}

#[test]
fn seeded_hybrid_verify_refuses_non_world_key_and_cross_world_symbol_leaks() {
    use crate::hybrid_verify::check_surface_world_isolation;

    for bad_json in [
        r#"{"app":{"id":"org.exact3.bad"},"worlds":{"garden":"exact-game-plant-life"}}"#,
        r#"{"app":{"id":"org.exact3.bad"},"worlds":{"world":"exact-game-plant-life","extra":"exact-game-drift"}}"#,
        r#"{"app":{"id":"org.exact3.bad"},"worlds":["exact-game-plant-life"]}"#,
        r#"{"app":{"id":"org.exact3.bad"},"worlds":{"world":""}}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.json"), bad_json).unwrap();
        let err = resolve_expectations(&HybridVerifyOptions {
            app_dir: Some(dir.path().to_path_buf()),
            ..Default::default()
        })
        .expect_err("malformed or unsupported worlds map must fail closed");
        assert!(!err.is_empty());
    }

    // Each of the 5 worlds admits its own symbols while refusing any of the other 4 worlds.
    let all_five = [
        (
            "exact-game-plant-life",
            "exact_game_plant_life::hosted_world",
        ),
        (
            "exact-game-vector-swarm",
            "exact_game_vector_swarm::hosted_world",
        ),
        ("chronobounce", "chronobounce::hosted_world"),
        ("exact-game-drift", "exact_game_drift::hosted_from_args"),
        ("exact-game-greybox", "exact_game_greybox::hosted_from_args"),
    ];
    for (package, own_sym) in all_five {
        let ok_syms = format!("0000 T JNI_OnLoad\n0001 t {own_sym}\n");
        check_surface_world_isolation(package, &[], &ok_syms).unwrap();
        for (other, other_sym) in all_five {
            if other != package {
                let mixed = format!("{ok_syms}0002 t {other_sym}\n");
                let err = check_surface_world_isolation(package, &[], &mixed).unwrap_err();
                assert!(err.contains(other_sym.split_once("::").unwrap().0), "{err}");
            }
        }
    }
    let leaked_apple = "0000 T JNI_OnLoad\n0001 t exact_apple_world::ffi::exact_world_mount\n";
    let err =
        check_surface_world_isolation("exact-game-plant-life", &[], leaked_apple).unwrap_err();
    assert!(err.contains("exact_apple_world"), "{err}");
}

#[test]
fn seeded_check_cleartext_fails_closed_on_bool_ref_raw_aapt2_and_duplicate_application() {
    let base = "N: android=http://schemas.android.com/apk/res/android (line=1)\n  E: manifest (line=1)\n      E: application (line=2)\n        A: http://schemas.android.com/apk/res/android:extractNativeLibs(0x010104ea)=false\n";
    let explicit_false = format!(
        "{base}        A: http://schemas.android.com/apk/res/android:usesCleartextTraffic(0x010104ec)=false\n"
    );
    assert!(check_cleartext(base, false).is_ok());
    assert!(check_cleartext(&explicit_false, false).is_ok());

    // Fail closed on literal true, @bool resource reference, raw aapt2 boolean encodings,
    // and duplicate <application> elements when allow_cleartext is false.
    let bool_ref = format!(
        "{base}        A: http://schemas.android.com/apk/res/android:usesCleartextTraffic(0x010104ec)=@0x7f030001\n"
    );
    let raw_true = format!(
        "{base}        A: http://schemas.android.com/apk/res/android:usesCleartextTraffic(0x010104ec)=(type 0x12)0xffffffff\n"
    );
    let dup_app = format!(
        "{base}      E: application (line=9)\n        A: http://schemas.android.com/apk/res/android:usesCleartextTraffic(0x010104ec)=true\n"
    );
    for (label, tree) in [
        ("@bool resource ref", &bool_ref),
        ("raw aapt2 boolean true", &raw_true),
        ("duplicate application", &dup_app),
    ] {
        assert!(
            check_cleartext(tree, false).is_err(),
            "{label} must fail closed when allow_cleartext=false"
        );
    }
    // Duplicate <application> fails closed even when allow_cleartext=true (malformed manifest).
    assert!(check_cleartext(&dup_app, true).is_err());
    // Explicit allow_cleartext=true admits @bool and raw true on a single <application>.
    assert!(check_cleartext(&bool_ref, true).is_ok());
    assert!(check_cleartext(&raw_true, true).is_ok());
}

#[test]
fn hybrid_verify_admits_allowlisted_bundled_images_including_deflated_and_uppercase() {
    let so = elf(PAGE);
    let dex_plain = minimal_dex("Lexact/android/ExactActivity;");
    let plain_exp = HybridExpectation {
        package: "com.exact.hello".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };

    // Valid bundled image assets under assets/app_assets/ (including >16 total ZIP entries,
    // deflated method=8 entries, and uppercase extension).
    let mut entries: Vec<(String, Vec<u8>, u16)> = vec![
        ("AndroidManifest.xml".into(), b"manifest".to_vec(), 0),
        ("resources.arsc".into(), b"res".to_vec(), 0),
        ("classes.dex".into(), dex_plain.clone(), 0),
        ("assets/app.plan".into(), minimal_plan_bytes().to_vec(), 0),
        ("lib/arm64-v8a/libexact_android.so".into(), so.clone(), 0),
    ];
    for i in 0..18 {
        entries.push((
            format!("assets/app_assets/images/photo-{i}.jpg"),
            b"\xff\xd8\xff\xe0jpg".to_vec(),
            0,
        ));
    }
    entries.push((
        "assets/app_assets/images/Hero.PNG".into(),
        b"\x89PNG\r\n\x1a\n".to_vec(),
        0,
    ));
    entries.push((
        "assets/app_assets/images/icon.bmp".into(),
        b"BM\x00\x00".to_vec(),
        8,
    ));
    let refs: Vec<(&str, &[u8], u16)> = entries
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    let apk = build_zip(&refs, true);
    let sizes = verify_hybrid_with(
        &apk,
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false),
    )
    .expect("hybrid APK with 20 allowlisted bundled images under assets/app_assets/ must pass");
    assert!(sizes.resources >= 18 * 7);
}

#[test]
fn seeded_hybrid_verify_refuses_bad_bundled_assets_empty_deflated_and_entry_overflow() {
    let so = elf(PAGE);
    let dex_plain = minimal_dex("Lexact/android/ExactActivity;");
    let plain_exp = HybridExpectation {
        package: "com.exact.hello".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };

    // Seeded refusals: traversal, backslash, double slash, dot segment, dotfile/dotdir,
    // non-image extension, wrong prefix, stored-empty and deflated-empty assets.
    for (bad_name, payload, method, expected_err) in [
        (
            "assets/app_assets/../app.plan.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/sub\\..\\evil.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets//photo.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/./photo.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/.git/photo.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/.hidden.png",
            &b"png"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/script.sh",
            &b"#!/bin/sh"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/pic.avif",
            &b"avif"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/images/photo.jpg",
            &b"jpg"[..],
            0,
            "unexpected hybrid APK entry",
        ),
        (
            "assets/app_assets/images/empty.png",
            &b""[..],
            0,
            "bundled image asset assets/app_assets/images/empty.png is empty",
        ),
        (
            "assets/app_assets/images/empty-deflated.png",
            &b""[..],
            8,
            "bundled image asset assets/app_assets/images/empty-deflated.png is empty",
        ),
    ] {
        let bad_apk = build_zip(
            &[
                ("AndroidManifest.xml", b"manifest", 0),
                ("resources.arsc", b"res", 0),
                ("classes.dex", &dex_plain, 0),
                ("assets/app.plan", minimal_plan_bytes(), 0),
                ("lib/arm64-v8a/libexact_android.so", &so, 0),
                (bad_name, payload, method),
            ],
            true,
        );
        let err = verify_hybrid_with(
            &bad_apk,
            &HybridVerifyOptions::default(),
            &plain_exp,
            &MockTools::plain("com.exact.hello", false),
        )
        .unwrap_err();
        assert!(
            err.contains(expected_err),
            "bad entry {bad_name}: expected {expected_err:?}, got {err:?}"
        );
    }

    // Seeded non-image entry overflow (> 16 non-image entries via extra classesN.dex).
    let mut too_many_core: Vec<(String, Vec<u8>, u16)> = vec![
        ("AndroidManifest.xml".into(), b"manifest".to_vec(), 0),
        ("resources.arsc".into(), b"res".to_vec(), 0),
        ("classes.dex".into(), dex_plain.clone(), 0),
        ("assets/app.plan".into(), minimal_plan_bytes().to_vec(), 0),
        ("lib/arm64-v8a/libexact_android.so".into(), so.clone(), 0),
    ];
    for i in 2..=14 {
        too_many_core.push((format!("classes{i}.dex"), dex_plain.clone(), 0));
    }
    let core_refs: Vec<(&str, &[u8], u16)> = too_many_core
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    let err = verify_hybrid_with(
        &build_zip(&core_refs, true),
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false),
    )
    .unwrap_err();
    assert!(err.contains("more than 16 non-image entries"), "{err}");

    // Seeded total ZIP entry overflow (> 512 total entries).
    let mut too_many_total: Vec<(String, Vec<u8>, u16)> = vec![
        ("AndroidManifest.xml".into(), b"manifest".to_vec(), 0),
        ("resources.arsc".into(), b"res".to_vec(), 0),
        ("classes.dex".into(), dex_plain.clone(), 0),
        ("assets/app.plan".into(), minimal_plan_bytes().to_vec(), 0),
        ("lib/arm64-v8a/libexact_android.so".into(), so.clone(), 0),
    ];
    for i in 0..508 {
        too_many_total.push((format!("assets/app_assets/p{i}.png"), b"png".to_vec(), 0));
    }
    let total_refs: Vec<(&str, &[u8], u16)> = too_many_total
        .iter()
        .map(|(n, b, m)| (n.as_str(), b.as_slice(), *m))
        .collect();
    let err = verify_hybrid_with(
        &build_zip(&total_refs, true),
        &HybridVerifyOptions::default(),
        &plain_exp,
        &MockTools::plain("com.exact.hello", false),
    )
    .unwrap_err();
    assert!(err.contains("ZIP directory is malformed"), "{err}");
}

#[test]
fn seeded_hybrid_verify_admits_uncompressed_videos_and_refuses_compressed_or_oversized() {
    let so = elf(PAGE);
    let dex = minimal_dex("Lexact/android/ExactActivity;");
    let exp = HybridExpectation {
        package: "com.exact.video".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };

    // Valid uncompressed .mp4 and .m4v assets under assets/app_assets/ pass.
    let ok_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            (
                "assets/app_assets/videos/demo.mp4",
                b"\x00\x00\x00\x18ftypmp42",
                0,
            ),
            (
                "assets/app_assets/videos/intro.m4v",
                b"\x00\x00\x00\x18ftypM4V ",
                0,
            ),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let sizes = verify_hybrid_with(
        &ok_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .expect("uncompressed .mp4/.m4v bundled assets must pass verify-hybrid");
    assert!(sizes.resources >= 24);

    // Seed: compressed (method = 8) .mp4 fails closed (AssetManager.openFd requires stored).
    let deflated = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/videos/demo.mp4", b"deflated-mp4", 8),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &deflated,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .unwrap_err();
    assert!(err.contains("stored uncompressed"), "{err}");

    // Seed: empty .mp4 fails closed.
    let empty_mp4 = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/videos/empty.mp4", b"", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &empty_mp4,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .unwrap_err();
    assert!(err.contains("is empty"), "{err}");

    // Seed: path traversal .mp4 fails closed.
    let traversal = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/../escape.mp4", b"mp4", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &traversal,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .unwrap_err();
    assert!(err.contains("unexpected hybrid APK entry"), "{err}");

    // Seed: per-clip (> 10 MiB) and total (> 32 MiB) video bounds fail closed.
    let too_big_clip = vec![0xAAu8; (10 * 1024 * 1024) + 1];
    let clip_err = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/videos/huge.mp4", &too_big_clip, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &clip_err,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .unwrap_err();
    assert!(err.contains("exceeds per-clip limit"), "{err}");

    let chunk = vec![0x55u8; 9 * 1024 * 1024];
    let total_err = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/videos/a.mp4", &chunk, 0),
            ("assets/app_assets/videos/b.mp4", &chunk, 0),
            ("assets/app_assets/videos/c.mp4", &chunk, 0),
            ("assets/app_assets/videos/d.mp4", &chunk, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &total_err,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.video", false),
    )
    .unwrap_err();
    assert!(err.contains("bundled video assets total"), "{err}");
}

#[test]
fn seeded_hybrid_verify_validates_launch_exls_and_enforces_p9_1240_002() {
    let so = elf(PAGE);
    let dex = minimal_dex("Lexact/android/ExactActivity;");
    let plan = minimal_plan_bytes();
    let exp = HybridExpectation {
        package: "com.exact.shop".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let valid_exls = exact_loader::exls::encode(&exact_loader::exls::ExlsManifest {
        flags: 0,
        plan_sha256_prefix: exact_loader::exls::sha256_prefix_8(plan),
        pre_url_rows: vec![exact_loader::exls::ExlsRow {
            method: "POST".into(),
            url: "https://shop.example/api".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: br#"{"query":"query Home{id}"}"#.to_vec(),
        }],
    })
    .unwrap();
    let ok_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", plan, 0),
            ("assets/launch.exls", &valid_exls, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    verify_hybrid_with(
        &ok_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.shop", false),
    )
    .expect("valid uncompressed EXLS matching app.plan must pass");

    // Seed 1: mismatched plan digest (stale EXLS) refused!
    let other_plan =
        compile_android_plan_bytes("component App:\n  view:\n    main:\n      text(\"Other\")\n");
    let stale_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", &other_plan, 0),
            ("assets/launch.exls", &valid_exls, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &stale_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.shop", false),
    )
    .unwrap_err();
    assert!(err.contains("exls.plan-digest"), "{err}");

    // Seed 2: empty EXLS (zero rows, P9 violation) refused!
    let empty_exls = exact_loader::exls::encode(&exact_loader::exls::ExlsManifest {
        flags: 0,
        plan_sha256_prefix: exact_loader::exls::sha256_prefix_8(plan),
        pre_url_rows: vec![],
    })
    .unwrap();
    let empty_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", plan, 0),
            ("assets/launch.exls", &empty_exls, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &empty_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.shop", false),
    )
    .unwrap_err();
    assert!(err.contains("zero launch rows"), "{err}");

    // Seed 3: compressed EXLS (method != 0) refused!
    let comp_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", plan, 0),
            ("assets/launch.exls", &valid_exls, 8),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &comp_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.shop", false),
    )
    .unwrap_err();
    assert!(err.contains("uncompressed"), "{err}");

    // Seed 4: compressed app.plan (method != 0) must be refused instead of bypassing exls.plan-digest!
    let comp_plan_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", b"TAMPERED-PLAN", 8),
            ("assets/launch.exls", &valid_exls, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &comp_plan_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.shop", false),
    )
    .unwrap_err();
    assert!(
        err.contains("assets/app.plan") && err.contains("uncompressed"),
        "{err}"
    );
}

#[test]
fn seeded_hybrid_verify_admits_uncompressed_fonts_and_refuses_compressed_or_empty() {
    let so = elf(PAGE);
    let dex = minimal_dex("Lexact/android/ExactActivity;");
    let exp = HybridExpectation {
        package: "com.exact.fonts".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };

    let ok_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            (
                "assets/font-stacks.json",
                br#"{"8":["CustomHeavy","sans-serif"]}"#,
                0,
            ),
            (
                "assets/app_assets/fonts/CustomHeavy.ttf",
                b"\x00\x01\x00\x00sfnt",
                0,
            ),
            ("assets/app_assets/fonts/Display.otf", b"OTTOfont", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let sizes = verify_hybrid_with(
        &ok_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .expect("uncompressed .ttf/.otf bundled fonts and font-stacks.json must pass verify-hybrid");
    assert!(sizes.resources >= 16);

    // Seed 1: compressed .ttf refused.
    let deflated = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            (
                "assets/app_assets/fonts/CustomHeavy.ttf",
                b"\x00\x01\x00\x00sfnt",
                8,
            ),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &deflated,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(err.contains("uncompressed"), "{err}");

    // Seed 2: empty .ttf refused.
    let empty_font = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/fonts/CustomHeavy.ttf", b"", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &empty_font,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(err.contains("is empty"), "{err}");

    // Seed 3: empty font-stacks.json refused.
    let empty_stacks = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/font-stacks.json", b"", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &empty_stacks,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(err.contains("font-stacks.json is empty"), "{err}");

    // Seed 4: traversal in bundled font path refused.
    let traversal = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/app_assets/../evil.ttf", b"\x00\x01\x00\x00sfnt", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &traversal,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(err.contains("unexpected hybrid APK entry"), "{err}");

    // Seed 5: compressed font-stacks.json must be refused fail-closed (never skip JSON validation).
    let compressed_stacks = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/font-stacks.json", b"{bad json", 8),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &compressed_stacks,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(
        err.contains("font-stacks.json") && err.contains("uncompressed"),
        "{err}"
    );

    // Seed 6: malformed uncompressed font-stacks.json refused.
    let malformed_stacks = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("assets/font-stacks.json", b"{not-json", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &malformed_stacks,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("com.exact.fonts", false),
    )
    .unwrap_err();
    assert!(err.contains("is not valid JSON"), "{err}");

    // Seed 7: build.sh stores .json uncompressed so font-stacks.json is verified on real APKs.
    let build_sh = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../hybrid/build.sh"),
    )
    .expect("read android/hybrid/build.sh");
    assert!(
        build_sh.contains("-0 .json"),
        "android/hybrid/build.sh must pass `-0 .json` to aapt2 link"
    );
}

#[path = "hybrid_verify_dynamic_tests.rs"]
mod dynamic_colour_tests;
#[path = "hybrid_verify_path_tests.rs"]
mod project_path_tests;
