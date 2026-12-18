use super::*;

const TRIP: &str = r#"component Trip:
  state day = "2028-02-28"
  state start = "2028-02-01"
  state hour = "23:30"
  state log = "Waiting"
  state locked = false
  action edit(v: string):
    day = v
    log = "Input " + v
    locked = v == "2028-03-05"
  action setHour(v: string):
    hour = v
  action commit(v: string):
    log = log + " change " + v
  action move:
    start = "2028-03-01"
  view:
    column:
      input type="date" value=day min=start max="2028-03-31" input=edit change=commit disabled=locked testId="day" aria-label="Date"
      input type="time" min="22:30" max="02:00" value=hour input=setHour change=commit testId="hour" aria-label="Time"
      input type="date" min="2028-02-01" max="2027-01-01" readonly=true value=day testId="locked" aria-label="Fixed"
      input type="time" min="bad" max="bad" disabled=true value=hour testId="off" aria-label="Disabled"
      button "March" press=move testId="move"
      text log
"#;

fn trip() -> Host<(), impl Http> {
    let plan = contract::compile(TRIP).unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (420, 490)).unwrap();
    host.frame().unwrap();
    host
}

fn controls(host: &Host<(), impl Http>) -> Vec<Control> {
    project::<false>(
        &mut Vec::new(),
        &host.surface(),
        None,
        Visits::default(),
        false,
        &HashMap::new(),
        Pictures::default(),
        #[cfg(feature = "world-trial")]
        &mut Receipt::default(),
    )
    .unwrap()
    .1
}

#[test]
fn seeded_picker_projects_the_value_and_name_without_an_editor() {
    let host = trip();
    let controls = controls(&host);
    for (id, kind, title, name) in [
        ("day", Kind::Date, "2028-02-28", "Date"),
        ("hour", Kind::Time, "23:30", "Time"),
    ] {
        let node = host.find(id).unwrap();
        let c = controls.iter().find(|c| c.target.node == node).unwrap();
        assert_eq!(c.kind, kind);
        assert_eq!(c.title, title);
        assert_eq!(c.name, name);
    }
}

use exact_core_engine::forms::Picker;
use std::sync::Arc;

fn selected(controls: &[Control], name: &str) -> (Target, Arc<Picker>) {
    let c = controls.iter().find(|c| c.name == name).unwrap();
    (c.target, c.picker.clone().unwrap())
}

#[test]
fn seeded_picker_obeys_civil_bounds_and_cannot_replay_or_retarget_a_choice() {
    let mut host = trip();
    let mut drafts = input::Pickers::default();
    let first = drafts.stage(controls(&host), 0);
    let (date, day) = selected(&first, "Date");
    let (time, hour) = selected(&first, "Time");
    let (read, locked) = selected(&first, "Fixed");
    let (disabled, off) = selected(&first, "Disabled");
    for text in ["2028-01-31", "2028-02-30", "2028-04-01", "2028-2-2"] {
        assert!(!day.accepts(text), "{text}");
    }
    assert!(day.accepts("2028-02-29") && day.accepts("") && day.accepts("2028-03-31"));
    assert!(locked.accepts("2028-02-01") && locked.max.is_none());
    assert!(off.accepts("15:00") && off.min.is_none() && off.max.is_none());
    assert!(!drafts.take(read, &locked, "", host.engine()));
    assert!(!drafts.take(disabled, &off, "", host.engine()));
    for text in ["22:30", "23:59", "00:00", "02:00"] {
        assert!(hour.accepts(text), "{text}");
    }
    for text in ["02:01", "22:29", "12:00", "24:00", "22:60", "0:05"] {
        assert!(!hour.accepts(text), "{text}");
    }
    host.press(host.find("move").unwrap()).unwrap();
    host.frame().unwrap();
    // The limit changed on the worker before the updated field reached GTK.
    assert!(!drafts.take(date, &day, "2028-03-03", host.engine()));
    let next = drafts.stage(controls(&host), 0);
    let (_, march) = selected(&next, "Date");
    assert!(!march.accepts("2028-02-29"));
    assert!(drafts.take(time, &hour, "00:01", host.engine()));
    assert!(!drafts.take(time, &hour, "00:01", host.engine()));
    drafts.stage(Vec::new(), 0);
    let again = drafts.stage(controls(&host), 0);
    assert!(!drafts.take(date, &march, "2028-03-04", host.engine()));
    let (_, current) = selected(&again, "Date");
    assert!(drafts.take(date, &current, "2028-03-04", host.engine()));
}

#[test]
fn seeded_picker_shares_input_then_change_and_rechecks_after_input() {
    for (name, text, expected) in [
        ("Date", "2028-02-29", "Input 2028-02-29 change 2028-02-29"),
        ("Date", "", "Input change"),
        ("Date", "2028-03-05", "Input 2028-03-05"),
        ("Time", "00:01", "Waiting change 00:01"),
        ("Time", "12:00", "Waiting"),
        ("Fixed", "2028-02-26", "Waiting"),
    ] {
        let mut host = trip();
        let (target, picker) = selected(&controls(&host), name);
        host.input(Action::Pick(target, picker, text.to_owned()))
            .unwrap();
        host.frame().unwrap();
        let shown = controls(&host);
        assert!(
            shown.iter().any(|c| c.title == expected),
            "{name} {text} {:?}",
            shown.iter().map(|c| &c.title).collect::<Vec<_>>()
        );
    }
}

fn open(button: &Button, parent: &Window) -> Window {
    button.emit_clicked();
    let mut dialogs = Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<Window>().ok())
        .filter(|w| w.is_visible() && w.transient_for().as_ref() == Some(parent));
    let dialog = dialogs.next().expect("one picker");
    assert!(dialogs.next().is_none());
    dialog
}

fn widgets(root: &Widget) -> Vec<Widget> {
    let mut all = Vec::new();
    let mut next = root.first_child();
    while let Some(child) = next {
        next = child.next_sibling();
        if child.is::<gtk4::Box>() {
            all.extend(widgets(&child));
        } else {
            all.push(child);
        }
    }
    all
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_picker_keeps_civil_dates_and_retires_open_drafts_on_new_bounds() {
    let mut host = trip();
    let mut drafts = input::Pickers::default();
    let first = drafts.stage(controls(&host), 0);
    let day = first.iter().find(|c| c.name == "Date").unwrap();
    let (tx, rx) = mpsc::channel();
    let field = forms::picker::Field::new(day.target, tx);
    let parent = Window::new();
    parent.set_child(Some(&field.button));
    field.update(day, day.picker.as_ref().unwrap());
    parent.present();
    let dialog = open(&field.button, &parent);
    assert_eq!(open(&field.button, &parent), dialog);
    let items = widgets(dialog.upcast_ref());
    let entry = items
        .iter()
        .find_map(|w| w.downcast_ref::<Entry>())
        .unwrap();
    let calendar = items
        .iter()
        .find_map(|w| w.downcast_ref::<gtk4::Calendar>())
        .unwrap();
    let apply = items
        .iter()
        .filter_map(|w| w.downcast_ref::<Button>())
        .find(|b| b.label().as_deref() == Some("Apply"))
        .unwrap();
    for text in ["0001-01-01", "9999-12-31", "2011-12-30"] {
        entry.set_text(text);
        assert_eq!(
            format!(
                "{:04}-{:02}-{:02}",
                calendar.year(),
                calendar.month() + 1,
                calendar.day()
            ),
            text
        );
        assert!(!apply.is_sensitive());
    }
    calendar.select_day(&glib::DateTime::from_iso8601("2028-02-29T12:00:00Z", None).unwrap());
    assert_eq!(entry.text(), "2028-02-29");
    assert!(apply.is_sensitive());
    let refresh = |drafts: &mut input::Pickers, host: &Host<_, _>| {
        let frame = drafts.stage(controls(host), 0);
        let date = frame.iter().find(|c| c.name == "Date").unwrap();
        field.update(date, date.picker.as_ref().unwrap());
    };
    refresh(&mut drafts, &host);
    assert!(dialog.is_visible());
    host.press(host.find("move").unwrap()).unwrap();
    host.frame().unwrap();
    refresh(&mut drafts, &host);
    assert!(!dialog.is_visible());
    apply.emit_clicked();
    assert!(rx.try_recv().is_err());
    parent.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_picker_discards_unmapped_drafts_and_sends_the_visible_time_once() {
    let host = trip();
    let frame = controls(&host);
    let time = frame.iter().find(|c| c.name == "Time").unwrap();
    let (tx, rx) = mpsc::channel();
    let field = forms::picker::Field::new(time.target, tx);
    let parent = Window::new();
    parent.set_child(Some(&field.button));
    field.update(time, time.picker.as_ref().unwrap());
    parent.present();
    let old = open(&field.button, &parent);
    field.button.set_visible(false);
    assert!(!old.is_visible());
    field.button.set_visible(true);
    let dialog = open(&field.button, &parent);
    let items = widgets(dialog.upcast_ref());
    let entry = items
        .iter()
        .find_map(|w| w.downcast_ref::<Entry>())
        .unwrap();
    let mut choices = items
        .iter()
        .filter_map(|w| w.downcast_ref::<gtk4::DropDown>());
    let (hours, minutes) = (choices.next().unwrap(), choices.next().unwrap());
    let apply = items
        .iter()
        .filter_map(|w| w.downcast_ref::<Button>())
        .find(|b| b.label().as_deref() == Some("Apply"))
        .unwrap();
    entry.set_text("1:");
    apply.emit_clicked();
    assert!(dialog.is_visible());
    hours.set_selected(1);
    assert!(!apply.is_sensitive());
    minutes.set_selected(59);
    assert_eq!(entry.text(), "01:59");
    assert!(apply.is_sensitive());
    apply.emit_clicked();
    apply.emit_clicked();
    assert!(
        matches!(rx.try_recv(), Ok(Action::Pick(t, _, text)) if t==time.target && text=="01:59")
    );
    assert!(rx.try_recv().is_err());
    parent.close();
}

const ATTACH: &str = r#"component Attach:
  state log = "Waiting"
  state photos = false
  action preview(files: Picked[]):
    let next = "Input " + files.map(f => f.name).join(",")
    log = next
    photos = next == "Input lock"
  action picked(files: Picked[]):
    log = log + " then " + files.map(f => f.path + " " + f.type + " " + f.size.toString()).join(",")
  view:
    column:
      input type="file" accept="image/*" multiple input=preview change=picked aria-label="Attach" testId="files" disabled=photos
      input type="file" change=picked aria-label="Single"
      input type="file" aria-label="Display only"
      text log
"#;

fn attach() -> Host {
    let mut host = Host::boot(contract::compile(ATTACH).unwrap(), "/", (), (), (400, 500)).unwrap();
    host.frame().unwrap();
    host
}

#[test]
fn seeded_file_input_projects_an_accessible_button() {
    let host = attach();
    let frame = controls(&host);
    let (t, field) = selected(&frame, "Attach");
    assert_eq!(field.kind, Kind::File);
    assert_eq!(t.node, host.find("files").unwrap());
    let filter = field.file.as_ref().unwrap();
    assert_eq!(filter.accept, "image/*");
    assert!(filter.multiple);
    let (_, one) = selected(&frame, "Single");
    assert!(!one.file.as_ref().unwrap().multiple);
}

#[test]
fn seeded_file_input_delivers_one_ordered_list_to_the_current_field() {
    let mut host = attach();
    let mut staged = input::Pickers::default();
    let first = staged.stage(controls(&host), 0);
    let (t, field) = selected(&first, "Attach");
    let (single, _) = selected(&first, "Single");
    let (plain, _) = selected(&first, "Display only");
    let a = ["app:/tmp/picked/a/0", "one", "text/plain", "3"];
    let b = ["app:/tmp/picked/a/1", "two", "image/png", "77"];
    let both = [a, b].concat().join("\0");
    assert!(host.pick_files(plain, &a.join("\0")).unwrap());
    assert!(!host.pick_files(plain, &both).unwrap());
    assert!(!host.pick_files(single, &both).unwrap());
    assert!(!host.pick_files(t, &both.replace("/a/", "/../")).unwrap());
    assert!(host.pick_files(t, &both).unwrap());
    host.frame().unwrap();
    let next = staged.stage(controls(&host), 0);
    assert!(next.iter().any(|c| c.title
        == "Input one,two then app:/tmp/picked/a/0 text/plain 3,app:/tmp/picked/a/1 image/png 77"));
    assert!(staged.current(t, &field));
    assert!(host
        .pick_files(t, &a.join("\0").replace("one", "lock"))
        .unwrap());
    host.frame().unwrap();
    let last = staged.stage(controls(&host), 0);
    assert!(last.iter().any(|c| c.title == "Input lock"));
    assert!(!host.pick_files(t, &both).unwrap());
    staged.stage(Vec::new(), 0);
    staged.stage(controls(&host), 0);
    assert!(!staged.current(t, &field));
}

#[test]
fn seeded_collection_files_recheck_the_displayed_filter_before_dispatch() {
    use exact_engine_api::{Engine, Event, FieldAction, FileSelection, ShownInputs, Verdict};
    let mut host = attach();
    let (target, _) = selected(&controls(&host), "Attach");
    let identity = host.engine.shown_identity();
    let revision = host.snapshot().header.revision;
    let mut deliver = |accept: &str, multiple, generation| {
        let selection = FileSelection {
            accept: accept.into(),
            multiple,
            wire: ["app:/tmp/picked/key/0", "lock", "text/plain", "4"].join("\0"),
        };
        let field = Event::Field {
            node: target.node,
            action: FieldAction::Files(Box::new(selection)),
        };
        assert_eq!(
            host.engine
                .post_shown(identity, revision, generation, field),
            Verdict::Queued
        );
        host.engine.run()
    };
    assert_eq!(deliver("", true, target.generation), Verdict::Dropped);
    assert_eq!(
        deliver("image/*", false, target.generation),
        Verdict::Dropped
    );
    assert_eq!(
        deliver("image/*", true, target.generation + 1),
        Verdict::Dropped
    );
    // The filter is advisory. Input disables the field before change.
    assert_eq!(
        deliver("image/*", true, target.generation),
        Verdict::Accepted
    );
    host.settle().unwrap();
    host.frame().unwrap();
    assert!(controls(&host).iter().any(|c| c.title == "Input lock"));
}
