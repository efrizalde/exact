use super::*;

#[test]
fn resident_preflight_admits_canvas_with_explicit_no_material_and_refuses_active_or_dynamic() {
    let fixture = crate::root().join("apple/tool/tests/canvas/resident");
    let dir = crate::root().join(format!(
        "target/lane/resident-canvas-material-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let cleanup = || {
        let _ = fs::remove_dir_all(&dir);
    };
    let result = (|| -> Result<()> {
        fs::copy(fixture.join("app.json"), dir.join("app.json")).map_err(|e| e.to_string())?;
        crate::tests::link_directory(fixture.join("data"), dir.join("data"))
            .map_err(|e| e.to_string())?;
        let contract_path = dir.join("app.contract");

        // 1. Baseline Canvas app is admitted.
        fs::write(
            &contract_path,
            r##"component App
  view
    column
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .map_err(|e| e.to_string())?;
        Resident::preflight("canvas-base", &dir)?;

        let snapshot = dir.join(".exact/capture");
        copy(&dir, &snapshot)?;
        assert!(!snapshot.join("data").exists());
        let stamp = prebuilt::stamp_with(
            "canvas-base",
            || Err("captured Canvas reached publication".into()),
            &snapshot.join("app.contract"),
            &dir,
            |_| Ok(()),
            None,
            None,
        );
        let message = stamp.err().unwrap().to_string();
        assert!(
            message.contains("captured Canvas reached publication"),
            "{message}"
        );
        assert!(!dir.join("canvas-workers").exists());
        assert!(!snapshot.join(".exact").exists());

        // 2. Explicit `backgroundMaterial="none"` on parent preserves admission.
        fs::write(
            &contract_path,
            r##"component App
  view
    column backgroundMaterial="none"
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .map_err(|e| e.to_string())?;
        Resident::preflight("canvas-none", &dir)?;

        // 3. Active `backgroundMaterial="glass"` is still refused.
        fs::write(
            &contract_path,
            r##"component App
  view
    column backgroundMaterial="glass"
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .map_err(|e| e.to_string())?;
        let glass_err = Resident::preflight("canvas-glass", &dir)
            .expect_err("Canvas + glass material must be refused")
            .to_string();
        assert!(
            glass_err.contains(
                "plans combining Canvas and native glass/materials are not yet supported on Apple"
            ),
            "{glass_err}"
        );

        // 4. Dynamic state-bound `backgroundMaterial` is still conservatively refused.
        fs::write(
            &contract_path,
            r##"component App
  state on = false
  view
    column backgroundMaterial=(on ? "glass" : "none")
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .map_err(|e| e.to_string())?;
        let dynamic_err = Resident::preflight("canvas-dyn", &dir)
            .expect_err("Canvas + dynamic material must be refused")
            .to_string();
        assert!(
            dynamic_err.contains(
                "plans combining Canvas and native glass/materials are not yet supported on Apple"
            ),
            "{dynamic_err}"
        );

        // 5. Standalone build preflight also refuses Canvas + active/dynamic material
        //    and passes Canvas + explicit `backgroundMaterial="none"` past material checks.
        let standalone = |src: &str| -> Result<Product> {
            fs::write(&contract_path, src).map_err(|e| e.to_string())?;
            build_app_from(
                Options {
                    simulator: true,
                    development: false,
                    reference: false,
                },
                "canvas-material-standalone",
                &contract_path,
            )
        };
        let standalone_glass = standalone(
            r##"component App
  view
    column backgroundMaterial="glass"
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .expect_err("standalone Canvas + glass material must be refused")
        .to_string();
        assert!(
            standalone_glass.contains(
                "plans combining Canvas and native glass/materials are not yet supported on Apple"
            ),
            "{standalone_glass}"
        );
        let standalone_dyn = standalone(
            r##"component App
  state on = false
  view
    column backgroundMaterial=(on ? "glass" : "none")
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .expect_err("standalone Canvas + dynamic material must be refused")
        .to_string();
        assert!(
            standalone_dyn.contains(
                "plans combining Canvas and native glass/materials are not yet supported on Apple"
            ),
            "{standalone_dyn}"
        );
        // Guard against building a real macOS app bundle if this test runs on macOS:
        // adding an unsupported style triggers the style refusal only *after* the Canvas+material
        // refusal check would have pushed its own message.
        let standalone_none = standalone(
            r##"component App
  view
    column backgroundMaterial="none"
      text "Probe" corner-shape="bevel"
      canvas surface=rectangle(36, "#d02020") width=100 height=32
"##,
        )
        .expect_err("probe style refusal stops before linking")
        .to_string();
        assert!(
            standalone_none.contains("corner_shape")
                && !standalone_none.contains("plans combining Canvas and native glass/materials"),
            "standalone Canvas with backgroundMaterial=\"none\" must not trip material refusal: {standalone_none}"
        );
        Ok(())
    })();
    cleanup();
    result.unwrap();
}
