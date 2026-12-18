//! The completion inventory is a checked projection of the door (LLP 1172.005 E11–E13, E20).
#[path = "completions/borrowing.rs"]
mod borrowing;
#[path = "completions/clock.rs"]
mod clock;
#[path = "completions/events.rs"]
mod events;
#[path = "completions/harness.rs"]
mod harness;
#[path = "completions/image_scene.rs"]
mod image_scene;
#[path = "completions/images.rs"]
mod images;
#[path = "completions/inventory.rs"]
mod inventory;
#[path = "completions/lifecycle.rs"]
mod lifecycle;
#[cfg(exact_native)]
#[path = "completions/native.rs"]
mod native;
#[path = "completions/replies.rs"]
mod replies;

// An exhaustive destructuring keeps new variants and fields visible to this audit. Paths
// above are rustc-resolved; these are the complete payloads of the current door enums.
fn closed_input(event: exact_engine_api::Event) {
    use exact_engine_api::Event;
    match event {
        #[cfg(exact_native)]
        Event::Native {
            target,
            kind,
            request,
            value,
        } => {
            let _ = (target, kind, request, value);
        }
        Event::KeyboardHeight { points } => {
            let _ = points;
        }
        Event::Press { node } | Event::ContextMenu { node } | Event::Enter { node } => {
            let _ = node;
        }
        Event::Text { node, text } | Event::Paste { node, text } => {
            let _ = (node, text);
        }
        #[cfg(not(exact_core_no_std))]
        Event::Pick { node, wire } => {
            let _ = (node, wire);
        }
        Event::Field { node, action } => {
            let _ = (node, action);
        }
        Event::Back => {}
        Event::DismissModal { modal_root_visit } => {
            let _ = modal_root_visit;
        }
        Event::Scroll {
            node,
            motion,
            position,
        } => {
            let _ = (node, motion, position);
        }
        Event::Clock { by_ms } => {
            let _ = by_ms;
        }
        Event::Observed { record, value } => {
            let _ = (record, value);
        }
        Event::Shown {
            revision,
            generation,
            input,
        } => {
            let _ = (revision, generation);
            closed_input(*input);
        }
        #[cfg(exact_native)]
        Event::Submit { target } => {
            let _ = target;
        }
    }
}
fn closed_clock(firing: exact_engine_api::ClockFiring) {
    let exact_engine_api::ClockFiring {
        arm,
        now_ms,
        step,
        live,
        arrival,
    } = firing;
    if let Some(exact_engine_api::LiveClockStep { cutoff_ms, samples }) = live {
        let _ = (cutoff_ms, samples, arrival);
    }
    let exact_engine_api::ArmedDeadline {
        time,
        construction,
        owner,
    } = arm;
    let exact_engine_api::Deadline {
        at_ms,
        now_ms: sampled,
        tolerance_ms,
    } = time;
    let exact_engine_api::Construction {
        session,
        generation,
        stamp,
    } = construction;
    if let Some(exact_engine_api::ClockStep {
        scheduled_ms,
        by_ms,
    }) = step
    {
        let _ = (scheduled_ms, by_ms);
    }
    let _ = (
        at_ms,
        sampled,
        tolerance_ms,
        session,
        generation,
        stamp,
        owner,
        now_ms,
    );
}
fn closed_reply(reply: exact_engine_api::Reply) {
    use exact_engine_api::Reply;
    match reply {
        Reply::Response {
            status,
            headers,
            body,
        } => {
            let _ = (status, headers, body);
        }
        Reply::Failed { kind, message } => {
            let _ = (kind, message);
        }
        Reply::Called(result) => {
            let _ = result;
        }
        Reply::Durable(completion) => {
            let _ = completion;
        }
        #[cfg(exact_canvas_draw)]
        Reply::Drawn(result) => {
            let _ = result;
        }
    }
}

#[test]
fn completion_matrix() {
    let table = inventory::load();
    let errors = inventory::verify(&table);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    let mut tested = std::collections::BTreeSet::new();
    for row in table.row.iter().filter(|r| {
        r.configuration
            .iter()
            .any(|c| c == inventory::receivers::configuration())
    }) {
        if row.status == "absent" {
            assert!(row.protocol.is_empty());
            closed_input(exact_engine_api::Event::Back);
            closed_reply(harness::response(0));
            println!(
                "{}: absent in both engines; closed door enums audited",
                row.id
            );
            continue;
        }
        // Equal protocol rows share a running acceptance check. Their scope and status
        // remain separate: a possible browser carrier is not a carried browser host.
        let (group, compares) = match row.kind.as_str() {
            "executor reply" if row.id == "x-draw" => ("draws", [true, true, true]),
            "durable receiver" => ("durable", [true, true, true]),
            "one-shot reply" | "executor reply" | "browser reply" => {
                ("replies", [true, true, true])
            }
            "clock" => ("clock", [true, true, true]),
            "input" if row.id == "b-shown" => ("shown", [true, true, true]),
            "input" if matches!(row.id.as_str(), "e-native-key" | "e-native-hover") => {
                ("readers", [true, true, true])
            }
            "input" if row.id == "e-native-submit" => ("submit", [true, true, true]),
            "input" if row.id.starts_with("e-native-") => ("native", [true, true, true]),
            "input" if row.id == "e-dialog-acknowledgement" => ("dialogs", [true, true, false]),
            "input policy" => ("policy", [false, true, true]),
            "host fact" if row.id == "f-presented-dialogs" => ("dialogs", [false, false, false]),
            "host fact" if row.id == "f-session-activity" => ("activity", [false, false, false]),
            "host fact" => ("images", [true, true, true]),
            "input" | "browser event"
                if row
                    .protocol
                    .iter()
                    .chain(&row.via)
                    .any(|p| p.ends_with("::Observed")) =>
            {
                ("observations", [true, true, true])
            }
            "input" | "browser event"
                if row
                    .protocol
                    .iter()
                    .chain(&row.via)
                    .any(|p| p.ends_with("::Shown")) =>
            {
                ("shown", [false, true, true])
            }
            "input" => ("input", [false, false, false]),
            other => panic!("{}: no running check for {other}", row.id),
        };
        if group == "dialogs" && !cfg!(exact_native) {
            assert_eq!(row.status, "interface");
            println!("{}: interface declared, native receiver absent", row.id);
            continue;
        }
        if tested.insert(group) {
            match group {
                #[cfg(exact_native)]
                "native" => native::completion_native_identity_matrix(),
                #[cfg(exact_native)]
                "dialogs" => {
                    dialogs::command_can_follow_the_revision_that_mounts_its_target();
                    dialogs::close_of_an_open_dialog_is_sent_and_close_of_a_closed_dialog_is_idle();
                }
                #[cfg(exact_native)]
                "readers" => {
                    native::selected_reader_kinds_run_their_authored_handlers();
                    native::native_key_inventory_records_identity_without_the_payload();
                }
                #[cfg(exact_native)]
                "policy" => native::field_policy_describes_the_shown_binding(),
                #[cfg(exact_native)]
                "submit" => native::captured_submit_checks_construction_and_target(),
                #[cfg(exact_canvas_draw)]
                "draws" => {
                    replies::draws_cannot_answer_http();
                    replies::draw_identity_matrix();
                }
                "durable" => {
                    replies::durable_cannot_answer_one_shot();
                    replies::durable_identity_and_recovery_matrix();
                }
                "replies" => { replies::reply_identity_matrix(); replies::reply_boot_aliases_are_refused(); replies::issuing_exposes_work_and_never_runs_a_reply_inline(); }
                "clock" => {
                    clock::completion_deadlines_use_both_seek_and_platform_monotonic_clocks();
                    clock::completion_captured_clock_checks_session_and_keeps_the_current_arm();
                    clock::completion_explorer_restored_timer_instance_alias();
                }
                "images" => images::completion_image_observations_compare_identity_and_keep_the_session_usable(),
                "observations" => { events::completion_observations_and_shown_inputs_check_identity_and_queue(); events::completion_live_scroll_observation_moves_only_the_interim_container(); events::completion_composition_waits_for_completion_and_cancellation_writes_nothing(); }
                "shown" => {
                    events::completion_known_current_inputs_and_shown_records_have_no_session_identity();
                    events::captured_shown_refuses_an_equal_revision_from_another_session_or_construction();
                }
                "activity" => {
                    lifecycle::reply_replays_through_the_same_suspension_door();
                    lifecycle::suspension_before_open_keeps_boot_and_its_first_publication_available();
                    lifecycle::the_publication_door_settles_an_inflight_revision_while_suspended();
                    lifecycle::the_image_companion_settles_its_own_flight_while_suspended();
                    lifecycle::posted_viewport_samples_keep_their_place_among_suspended_inputs();
                }
                "input" => events::completion_known_current_inputs_and_shown_records_have_no_session_identity(),
                _ => unreachable!(),
            }
        }
        assert_eq!(
            [
                row.compares.session,
                row.compares.generation,
                row.compares.owner
            ],
            compares,
            "{}: identity declaration differs from its measured protocol",
            row.id
        );
        println!("{}: {group} checked; interim={}", row.id, row.interim);
    }
    assert_eq!(
        tested.len(),
        8 + 5 * usize::from(cfg!(exact_native)) + usize::from(cfg!(exact_canvas_draw)),
    );
}

#[test]
fn drawing_reply_selection_matches_the_build_configuration() {
    let replies = inventory::receivers::current();
    assert_eq!(
        replies.contains("exact_engine_api::Reply::Drawn"),
        cfg!(exact_canvas_draw),
    );
    assert_eq!(
        replies.contains("exact_engine_api::Draws::take_draws"),
        cfg!(exact_canvas_draw),
    );
}

#[cfg(exact_native)]
#[path = "completions/dialogs.rs"]
mod dialogs;
