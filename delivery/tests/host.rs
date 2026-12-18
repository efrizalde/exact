//! The host session's launch, staging, demotion and crash-marker contract
//! (LLP 1172.014 E1, E3, E5; LLP 1193 D1).
#[allow(dead_code)]
mod common;

mod host_session {
    use super::common::{self, Fixture, Signed, NOW, SCHEMA};
    use exact_delivery::host::{HostSession, METADATA_JSON_LIMIT};
    use exact_delivery::{
        validate_origin_url, ActiveRelease, DeliveryBootstrap, Error, PriorTermination, ReleaseId,
    };
    use exact_trust::{serialize_root, TrustError};
    use std::collections::BTreeMap;

    const PLAN: &[u8] = b"embedded plan";
    const ORIGIN: &str = "https://updates.example/app";

    fn bootstrap_value(fixture: &Fixture) -> serde_json::Value {
        serde_json::json!({
            "domain": fixture.root.domain,
            "channel": fixture.root.channel,
            "origin": ORIGIN,
            "root_version": fixture.root.version,
            "root_text": String::from_utf8(fixture.bootstrap().root_bytes).unwrap(),
            "target": fixture.envelope.target,
            "runtime_abi": fixture.envelope.runtime_abi,
            "plan_format": fixture.envelope.plan_format,
            "schema_version": SCHEMA,
            "grants": fixture.envelope.grants,
            "linked_capabilities": fixture.envelope.linked_capabilities,
            "embedded_bundle_id": fixture.envelope.embedded_bundle_id,
        })
    }

    fn try_launch(
        fixture: &Fixture,
        prior: PriorTermination,
    ) -> exact_delivery::Result<HostSession> {
        std::fs::write(fixture.embedded.directory.join("main.plan"), PLAN).unwrap();
        let assets = serde_json::to_vec(&BTreeMap::from([("main.plan", common::blob(PLAN))]));
        HostSession::launch_bootstrap_assets_json(
            &serde_json::to_vec(&bootstrap_value(fixture)).unwrap(),
            fixture.dir.path().into(),
            fixture.embedded.directory.clone(),
            &assets.unwrap(),
            prior,
        )
    }

    fn launch(fixture: &Fixture) -> HostSession {
        try_launch(fixture, PriorTermination::Unknown).unwrap()
    }

    fn metadata(signed: &Signed) -> Vec<u8> {
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        serde_json::to_vec(&serde_json::json!({
            "timestamp": text(&signed.timestamp),
            "targets": text(&signed.targets),
            "manifest": text(&signed.manifest),
        }))
        .unwrap()
    }

    /// Verifies the metadata of release `sequence` and streams its missing blobs.
    fn stage(
        session: &mut HostSession,
        fixture: &Fixture,
        sequence: u64,
        plan: &[u8],
    ) -> ReleaseId {
        let signed = fixture.signed(sequence, &fixture.manifest(&[("main.plan", plan)]));
        let (id, missing) = session
            .stage_metadata_json(&metadata(&signed), NOW)
            .unwrap();
        assert_eq!(missing, vec![common::blob(plan)]);
        session
            .stage_blob_reader(id, missing[0].sha256, plan)
            .unwrap();
        id
    }

    fn asset(session: &HostSession) -> Vec<u8> {
        session.open_asset("main.plan").unwrap()
    }

    #[test]
    fn launch_accepts_an_expired_embedded_root_offline() {
        let fixture = Fixture::new();
        let json = serde_json::to_vec(&bootstrap_value(&fixture)).unwrap();
        // The fixture's root expired long before the device clock reads now.
        assert!(matches!(
            DeliveryBootstrap::parse_and_validate(&json),
            Err(Error::Trust(TrustError::RootExpired { .. }))
        ));
        assert!(matches!(
            DeliveryBootstrap::parse_and_validate_at(&json, 1),
            Err(Error::Trust(TrustError::FutureTimestamp { .. }))
        ));
        let (parsed, root) = DeliveryBootstrap::parse_for_launch(&json)
            .expect("an expired embedded root must still launch");
        assert_eq!((parsed.root_version, root.version), (1, 1));

        let session = try_launch(&fixture, PriorTermination::Unknown)
            .expect("an expired embedded root must still launch");
        assert_eq!(session.active_release(), ActiveRelease::Embedded);
        assert_eq!(session.boot_id(), None);
        assert_eq!(asset(&session), PLAN);
    }

    #[test]
    fn launch_refuses_a_forged_misaligned_unsafe_or_oversized_bootstrap() {
        let fixture = Fixture::new();
        let refuse = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut value = bootstrap_value(&fixture);
            change(&mut value);
            DeliveryBootstrap::parse_for_launch(&serde_json::to_vec(&value).unwrap()).unwrap_err()
        };
        let forged = refuse(&|value| {
            let text = value["root_text"].as_str().unwrap().to_string();
            let sig = text.rfind(' ').unwrap() + 1;
            let flipped = if &text[sig..sig + 1] == "0" { "1" } else { "0" };
            value["root_text"] = format!("{}{flipped}{}", &text[..sig], &text[sig + 1..]).into();
        });
        assert!(
            matches!(
                forged,
                Error::Trust(TrustError::InsufficientSignatures { .. })
            ),
            "a forged root signature must be refused, got {forged}"
        );
        for field in ["domain", "channel"] {
            let error = refuse(&|value| value[field] = "other.app".into());
            assert!(matches!(error, Error::Bootstrap(_)), "{field}: {error}");
        }
        let error = refuse(&|value| value["root_version"] = 2.into());
        assert!(matches!(error, Error::Bootstrap(_)), "{error}");
        let error = refuse(&|value| value["origin"] = "http://updates.example/app".into());
        assert!(matches!(error, Error::Bootstrap(_)), "{error}");
        let error = refuse(&|value| value["unknown"] = 1.into());
        assert!(matches!(error, Error::Json(_)), "{error}");
        let error = refuse(&|value| value["embedded_bundle_id"] = "x".repeat(33 * 1024).into());
        assert!(error.to_string().contains("exceeds"), "{error}");

        let mut never_valid = fixture.root.clone();
        never_valid.expires_at = never_valid.issued_at;
        let error = refuse(&|value| {
            value["root_text"] = String::from_utf8(fixture.sign(&serialize_root(&never_valid)))
                .unwrap()
                .into();
        });
        assert!(
            matches!(
                error,
                Error::Trust(TrustError::Malformed { .. } | TrustError::RootExpired { .. })
            ),
            "a root that expires when it is issued must be refused, got {error}"
        );
    }

    #[test]
    fn origin_urls_are_https_or_literal_loopback_http() {
        for good in [
            "https://updates.example",
            "https://updates.example:8443/app/v1",
            "https://updates.example/app/v1",
            "https://updates.example/app%20name/v%2f1",
            "https://[2001:db8::1]:443/app",
            "http://127.0.0.1:8080/app",
            "http://[::1]:9000/app",
            "http://127.0.0.1/app",
            "http://[::1]/app",
        ] {
            assert!(validate_origin_url(good), "{good}");
        }
        for bad in [
            "",
            "updates.example",
            "http://updates.example/app",
            "http://localhost/app",
            "http://127.0.0.1:0/app",
            "http://127.0.0.2:8080/app",
            "http://[::1]:0/app",
            "ftp://updates.example",
            "https://:443",
            "https://host.example:99999",
            "https://updates.example/app%",
            "https://updates.example/app%ff%f",
            "https://updates.example/%unknown",
            "https://host.example:0",
            "https://[invalid",
            "https://evil.example\"onclick=",
            "https://user@updates.example",
            "https://updates.example/app?x=1",
            "https://updates.example/app#top",
            "https://updates.example/a b",
            "https:///app",
            "https://updates.example\\app",
        ] {
            assert!(!validate_origin_url(bad), "{bad}");
        }
    }

    #[test]
    fn bundle_json_enforces_size_limit_and_lowercase_hex_before_verification() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let over = vec![b' '; exact_delivery::host::BUNDLE_JSON_LIMIT + 1];
        assert!(matches!(
            session.stage_and_activate_json(&over, NOW, || Some(NOW)),
            Err(Error::OversizedMetadata { bytes, limit })
                if bytes == exact_delivery::host::BUNDLE_JSON_LIMIT + 1
                    && limit == exact_delivery::host::BUNDLE_JSON_LIMIT
        ));

        // Uppercase hex digests are rejected by decode_hex and by stage_and_activate_json.
        let lower = "0123456789abcdef".repeat(4);
        let upper = "0123456789ABCDEF".repeat(4);
        assert!(exact_delivery::decode_hex(&lower).is_some());
        assert!(exact_delivery::decode_hex(&upper).is_none());

        let signed = fixture.signed(1, &fixture.manifest(&[("main.plan", b"v1")]));
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        let digest = exact_trust::sha256_bytes(b"v1");
        let hex_lower = exact_delivery::encode_hex(digest);
        let hex_upper = hex_lower.to_ascii_uppercase();
        let bundle_upper = serde_json::json!({
            "root_chain": [],
            "timestamp": text(&signed.timestamp),
            "targets": text(&signed.targets),
            "manifest": text(&signed.manifest),
            "blobs": {
                hex_lower: b"v1".to_vec(),
                hex_upper: b"v2".to_vec(),
            },
        });
        assert!(matches!(
            session.stage_and_activate_json(
                &serde_json::to_vec(&bundle_upper).unwrap(),
                NOW,
                || { Some(NOW) }
            ),
            Err(Error::BlobDigest)
        ));
    }

    #[test]
    fn metadata_over_the_limit_or_without_a_clock_is_refused_before_parsing() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let over = vec![b' '; METADATA_JSON_LIMIT + 1];
        assert!(matches!(
            session.stage_metadata_json(&over, NOW),
            Err(Error::OversizedMetadata { bytes, limit })
                if bytes == METADATA_JSON_LIMIT + 1 && limit == METADATA_JSON_LIMIT
        ));
        let at_limit = vec![b' '; METADATA_JSON_LIMIT];
        assert!(matches!(
            session.stage_metadata_json(&at_limit, NOW),
            Err(Error::Json(_))
        ));
        let signed = fixture.signed(1, &fixture.manifest(&[("main.plan", b"v1")]));
        assert!(matches!(
            session.stage_metadata_json(&metadata(&signed), 0),
            Err(Error::Trust(TrustError::ClockUnavailable))
        ));
        let mut with_now: serde_json::Value = serde_json::from_slice(&metadata(&signed)).unwrap();
        with_now["now"] = NOW.into();
        assert!(matches!(
            session.stage_metadata_json(&serde_json::to_vec(&with_now).unwrap(), NOW),
            Err(Error::Json(_))
        ));
    }

    #[test]
    fn activation_verifies_at_the_host_clock_it_samples() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let id = stage(&mut session, &fixture, 1, b"v1");
        let mut samples = 0;
        for clock in [None, Some(0), Some(NOW + 1_000)] {
            let refused = session.activate(id, || {
                samples += 1;
                clock
            });
            assert!(refused.is_err(), "activation at {clock:?} must be refused");
        }
        assert_eq!(
            samples, 3,
            "activation samples the host clock once per attempt"
        );
        drop(session);
        let mut session = launch(&fixture);
        assert_eq!(
            session.active_release(),
            ActiveRelease::Embedded,
            "expired or clockless activation must leave the embedded release active"
        );
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);
        assert_eq!(launch(&fixture).active_release(), ActiveRelease::Staged(id));
    }

    #[test]
    fn session_refusal_recovers_before_first_pixel_and_quarantines_the_revision() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let good = stage(&mut session, &fixture, 1, b"good");
        session.activate(good, || Some(NOW)).unwrap();
        drop(session);

        let mut session = launch(&fixture);
        session.mark_first_pixel(1).unwrap();
        assert!(matches!(session.reject_launch(), Err(Error::BootStage)));
        session.mark_healthy(30_001).unwrap();
        let bad = stage(&mut session, &fixture, 2, b"unlinked");
        session.activate(bad, || Some(NOW)).unwrap();
        drop(session);

        let mut owner = launch(&fixture);
        assert_eq!(asset(&owner), b"unlinked");
        assert!(matches!(
            launch(&fixture).reject_launch(),
            Err(Error::StaleBoot)
        ));
        assert!(matches!(
            owner.report_unhealthy("early", 1),
            Err(Error::BootStage)
        ));
        let attempt = owner.boot_id().unwrap();
        assert_eq!(owner.reject_launch().unwrap(), ActiveRelease::Staged(good));
        assert_eq!(asset(&owner), b"good");
        assert_ne!(owner.boot_id().unwrap(), attempt);
        assert!(matches!(
            owner.activate(bad, || Some(NOW)),
            Err(Error::Quarantined)
        ));

        // A different installed binary may also refuse the last good plan.
        assert_eq!(owner.reject_launch().unwrap(), ActiveRelease::Embedded);
        assert_eq!(asset(&owner), PLAN);
        assert!(!owner.crash_marker_slot().is_armed());
        assert!(matches!(owner.reject_launch(), Err(Error::StaleBoot)));
        drop(owner);
        assert_eq!(asset(&launch(&fixture)), PLAN);
        let refused = fixture.open().quarantined().unwrap();
        assert_eq!(
            refused.iter().map(|q| q.release).collect::<Vec<_>>(),
            [bad, good]
        );
    }

    #[test]
    fn report_unhealthy_then_suspend_and_resume_keep_the_recovered_release() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let id = stage(&mut session, &fixture, 1, b"v1");
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);

        let mut session = launch(&fixture);
        assert_eq!(session.active_release(), ActiveRelease::Staged(id));
        assert_eq!(asset(&session), b"v1");
        session.mark_first_pixel(1_000).unwrap();
        let next = session.report_unhealthy("broken route", 2_000).unwrap();
        assert_eq!(next, ActiveRelease::Embedded);
        assert_eq!(session.active_release(), ActiveRelease::Embedded);
        assert_eq!(asset(&session), PLAN);
        assert!(!session.crash_marker_slot().is_armed());

        session.suspend().unwrap();
        session
            .resume()
            .expect("resume must accept the recovered launch's activation epoch");
        assert_eq!(asset(&session), PLAN);
        session.mark_clean_exit().unwrap();
        drop(session);
        assert_eq!(launch(&fixture).active_release(), ActiveRelease::Embedded);
    }

    #[test]
    fn healthy_staged_release_resumes_across_suspend_cycles_with_marker_disarmed() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let id = stage(&mut session, &fixture, 1, b"v1");
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);

        let mut session = launch(&fixture);
        assert_eq!(session.active_release(), ActiveRelease::Staged(id));
        assert_eq!(asset(&session), b"v1");
        let slot = session.crash_marker_slot();
        assert!(slot.is_armed());

        session.mark_first_pixel(1_000).unwrap();
        session.mark_healthy(31_000).unwrap();
        assert!(!slot.is_armed());

        for cycle in 1..=2 {
            session.suspend().unwrap();
            assert!(!slot.is_armed());
            assert!(
                matches!(session.open_asset("main.plan"), Err(Error::StaleRelease)),
                "suspended session must not serve assets on cycle {cycle}"
            );
            session
                .resume()
                .expect("healthy staged release must resume cleanly");
            assert!(
                !slot.is_armed() && !slot.mark(32_000),
                "healthy resumed release must keep crash marker disarmed on cycle {cycle}"
            );
            assert_eq!(asset(&session), b"v1");
        }

        // Resuming an already-resumed session fails cleanly without disturbing active assets.
        assert!(matches!(session.resume(), Err(Error::StaleRelease)));
        assert_eq!(asset(&session), b"v1");

        drop(session);
        assert_eq!(launch(&fixture).active_release(), ActiveRelease::Staged(id));
    }

    #[test]
    fn crash_marker_slot_outlives_its_session_and_follows_its_arming() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let id = stage(&mut session, &fixture, 1, b"v1");
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);

        // Two sessions crash inside the stability window through a slot each one outlived.
        for _ in 0..2 {
            let mut session = launch(&fixture);
            assert_eq!(session.active_release(), ActiveRelease::Staged(id));
            let slot = session.crash_marker_slot();
            assert!(slot.is_armed(), "a staged boot arms its marker at launch");
            session.mark_first_pixel(1_000).unwrap();
            drop(session);
            assert!(
                slot.mark(1_500),
                "a retained slot writes after its session is gone"
            );
        }
        let mut session = launch(&fixture);
        assert_eq!(
            session.active_release(),
            ActiveRelease::Embedded,
            "two marks through retained slots must demote the staged release"
        );
        let slot = session.crash_marker_slot();
        assert!(!slot.mark(1_500), "the embedded release arms no marker");
        session.mark_clean_exit().unwrap();
        assert!(!slot.is_armed());
    }

    #[test]
    fn clean_exit_and_health_disarm_the_shared_slot() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let id = stage(&mut session, &fixture, 1, b"v1");
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);

        let mut session = launch(&fixture);
        let slot = session.crash_marker_slot();
        session.mark_first_pixel(1_000).unwrap();
        session.mark_healthy(31_000).unwrap();
        assert!(!slot.is_armed() && !slot.mark(31_500));
        drop(session);

        let mut session = launch(&fixture);
        assert_eq!(session.active_release(), ActiveRelease::Staged(id));
        let slot = session.crash_marker_slot();
        assert!(slot.is_armed());
        session.mark_clean_exit().unwrap();
        assert!(
            !slot.mark(1_500),
            "a clean exit must disarm every clone of the slot"
        );
    }

    #[test]
    fn first_ota_reuses_unchanged_embedded_assets_without_redownload() {
        let fixture = Fixture::new();
        let mut session = launch(&fixture);
        let shared = PLAN;
        let updated: &[u8] = b"v2-only-delta";
        let manifest = fixture.manifest(&[("main.plan", shared), ("extra.plan", updated)]);
        let signed = fixture.signed(1, &manifest);
        let (id, missing) = session
            .stage_metadata_json(&metadata(&signed), NOW)
            .unwrap();
        assert_eq!(
            missing,
            vec![common::blob(updated)],
            "unchanged embedded assets must be imported locally instead of redownloaded"
        );
        session
            .stage_blob_reader(id, common::blob(updated).sha256, updated)
            .unwrap();
        session.activate(id, || Some(NOW)).unwrap();
        drop(session);

        let session = launch(&fixture);
        assert_eq!(session.active_release(), ActiveRelease::Staged(id));
        assert_eq!(session.open_asset("main.plan").unwrap(), shared);
        assert_eq!(session.open_asset("extra.plan").unwrap(), updated);
    }
}
