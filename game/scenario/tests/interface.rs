use exact_game_core::*;
use exact_game_scenario::*;

struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn tick_one(read: &Read<'_>) -> ConditionValue {
    ConditionValue::new(read.tick() == Tick(1), read.tick().0.to_string())
}

#[test]
fn text_facing_interface_owns_names_targets_and_exposes_the_journal() {
    let start = Start::new(&(), 1, Identity::default());
    let bytes = data::encode(&start);
    assert_eq!(data::decode::<Start>(&bytes).unwrap(), start);
    let condition = Condition::new(String::from("tick one"), tick_one);
    assert_eq!(condition.name(), "tick one");
    let target = LookTarget::instance((7, 9), vec![1, 2, 3]);
    assert_eq!(target.instance_parts(), Some(((7, 9), &[1, 2, 3][..])));
    let report = Scenario::new("owned interface", Start::new(&(), 1, Identity::default()))
        .step(Step::advance(1))
        .expect(Expect::world(condition))
        .run::<Empty>();
    assert!(matches!(report.outcome(), RunOutcome::Opened));
    assert!(report.journal().is_empty());
    let line = LineReport::new(1, "line", Status::Passed, "seen");
    assert_eq!(line.position, 1);
    let pin = PinReport::new(
        1,
        Tick(1),
        2,
        3,
        PinEvidence::new("development", "aarch64-apple-darwin", true),
    );
    assert_eq!(pin.position, 1);
}

#[test]
fn portable_drive_needs_a_pin_even_if_its_world_check_passes() {
    let scenario = Scenario::new("world only", Start::new(&(), 1, Identity::default()))
        .step(Step::advance(1))
        .expect(Expect::world(Condition::new("tick one", tick_one)));
    scenario.run::<Empty>().assert();
    let refusal = scenario.drive().unwrap_err();
    assert!(refusal.contains(".expect(exact_game_scenario::Expect::pin(Default::default()))"));
    let fixed = scenario.expect(exact_game_scenario::Expect::pin(Default::default()));
    let mut drive = fixed.drive().unwrap();
    let hashes = exact_game_scenario::drive::<Empty>(&drive.encode()).unwrap();
    assert_eq!(hashes.len(), 1);
    assert_eq!(hashes[0].tick, Tick(1));

    drive.pins.clear();
    assert_eq!(
        exact_game_scenario::drive::<Empty>(&drive.encode()).unwrap_err(),
        refusal
    );
    let repeated = fixed.expect(Expect::pin(Default::default()));
    assert!(repeated.drive().unwrap_err().contains("distinct"));
}

fn drive_agrees(scenario: &Scenario, drive: &Drive) -> Result<(), String> {
    let hashes = exact_game_scenario::drive::<Empty>(&drive.encode())?;
    let report = scenario.run::<Empty>();
    if hashes.iter().zip(&report.pins).all(|(hash, pin)| {
        (hash.tick, hash.world, hash.emitted) == (pin.tick, pin.world, pin.emitted)
    }) {
        Ok(())
    } else {
        Err("drive and scenario pins differ".into())
    }
}

#[test]
fn drive_pins_admit_only_the_input_prefix_present_at_each_pin() {
    let scenario = Scenario::new(
        "pin prefixes",
        Start::new(&(), 7, Identity::default()).player(PlayerStart::new(Player(0), &["right"])),
    )
    .step(Step::advance(1))
    .expect(Expect::pin(Pin::default()))
    .step(Step::press(Player(0), "right"))
    .expect(Expect::pin(Pin::default()));
    let drive = scenario.drive().unwrap();
    drive_agrees(&scenario, &drive).unwrap();
    let mut seeded = drive;
    seeded.pins[0].input_cursor = seeded.inputs.len() as u64;
    assert!(drive_agrees(&scenario, &seeded).is_err());
}
