use super::super::tests::{
    app,
    handoff::{package, publish, SLOTS, SOURCE},
};
use super::*;

fn press(host: &mut Host, name: &str, request: Option<Request>) {
    host.frame().unwrap();
    host.press(host.find(name).unwrap()).unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert!(host.delivery.take() == request);
}

#[test]
fn seeded_live_gtk_keeps_state_on_handoff_and_reconciles_edits_on_recovery() {
    let (f, install) = app(api::Provider::Live, package(SOURCE, SLOTS).unwrap());
    let session = install.launch().unwrap();
    let content = install.load(&session).unwrap();
    let (mut owner, mut host) = Owner::start(
        install,
        session,
        content,
        (540, 480),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    let start = Instant::now();
    let second = package(&SOURCE.replace("Morning", "Evening"), SLOTS).unwrap();
    publish(&f, &owner.install, 1, &second);
    owner.painted(1, start).unwrap();
    owner.healthy(1, start + Duration::from_secs(30)).unwrap();
    press(&mut host, "more", None);
    press(&mut host, "check", Some(Request::Check));
    owner.check(&mut host).unwrap();
    press(&mut host, "apply", Some(Request::Activate));
    assert!(owner.adopt(&mut host).unwrap());
    host.frame().unwrap();
    assert_eq!(host.text("period").as_deref(), Some("Evening"));
    assert_eq!(host.text("release").as_deref(), Some("Content 1"));
    assert_eq!(host.text("value").as_deref(), Some("Count 1"));
    owner.painted(2, start).unwrap();
    owner.healthy(1, start + Duration::from_secs(31)).unwrap();
    press(&mut host, "more", None);
    assert!(owner
        .recover(&mut host, start + Duration::from_secs(2))
        .unwrap());
    host.frame().unwrap();
    assert_eq!(host.text("period").as_deref(), Some("Morning"));
    assert_eq!(host.text("release").as_deref(), Some("Content 0"));
    assert_eq!(host.text("value").as_deref(), Some("Count 2"));
}

#[test]
fn seeded_live_gtk_keeps_the_offer_bound_to_the_release_that_was_shown() {
    let (f, install) = app(api::Provider::Live, package(SOURCE, SLOTS).unwrap());
    let session = install.launch().unwrap();
    let content = install.load(&session).unwrap();
    let (mut owner, mut host) = Owner::start(
        install,
        session,
        content,
        (540, 480),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    let old = host.engine.session();
    let start = Instant::now();
    owner.painted(1, start).unwrap();
    let next = package(&SOURCE.replace("Morning", "Day"), SLOTS).unwrap();
    let seen = publish(&f, &owner.install, 1, &next);
    owner.check(&mut host).unwrap();
    assert!(owner.offer.is_none());
    owner.healthy(1, start + Duration::from_secs(30)).unwrap();
    owner.check(&mut host).unwrap();
    assert_eq!(owner.offer, Some(seen));
    let other = package(&SOURCE.replace("Morning", "Next"), SLOTS).unwrap();
    publish(&f, &owner.install, 2, &other);
    owner.check(&mut host).unwrap();
    assert_eq!(owner.offer, Some(seen));
    host.frame().unwrap();
    assert!(!owner.adopt(&mut host).unwrap());
    host.frame().unwrap();
    assert_eq!(host.engine.session(), old);
    assert!(!owner.facts.staged);
    assert_eq!(host.text("period").as_deref(), Some("Morning"));
    let new_meaning = package(SOURCE, &[("count", "different.meaning")]).unwrap();
    let cold = publish(&f, &owner.install, 3, &new_meaning);
    owner.check(&mut host).unwrap();
    assert!(owner.offer.is_none());
    assert_eq!(
        owner.install.launch().unwrap().active_release(),
        ActiveRelease::Staged(cold)
    );
    press(&mut host, "more", None);
    assert_eq!(host.text("value").as_deref(), Some("Count 1"));
}

#[test]
fn seeded_live_gtk_second_swap_keeps_the_first_signed_release_for_recovery() {
    let (f, install) = app(api::Provider::Live, package(SOURCE, SLOTS).unwrap());
    let session = install.launch().unwrap();
    let content = install.load(&session).unwrap();
    let (mut owner, mut host) = Owner::start(
        install,
        session,
        content,
        (540, 480),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    let start = Instant::now();
    for (id, label) in [(1, "Day"), (2, "Evening")] {
        host.frame().unwrap();
        owner.painted(id, start).unwrap();
        owner.healthy(id, start + Duration::from_secs(30)).unwrap();
        let next = package(&SOURCE.replace("Morning", label), SLOTS).unwrap();
        publish(&f, &owner.install, id, &next);
        owner.check(&mut host).unwrap();
        assert!(owner.offer.is_some(), "missing offer {id}");
        press(&mut host, "more", None);
        press(&mut host, "apply", Some(Request::Activate));
        assert!(host.ready_for_update(), "busy {id}");
        assert!(owner.adopt(&mut host).unwrap());
        assert_eq!(owner.facts.seq, id);
    }
    assert!(owner.recover(&mut host, start).unwrap());
    host.frame().unwrap();
    assert_eq!(host.text("period").as_deref(), Some("Day"));
    assert_eq!(host.text("release").as_deref(), Some("Content 1"));
    assert_eq!(host.text("value").as_deref(), Some("Count 2"));
}
