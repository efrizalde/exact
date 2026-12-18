use exact_windows_editor::Document;
use exact_windows_form::{AppPlan, Form, FormPlan, Keyboard};

const LETTER: &str = include_str!("../letter.contract");

fn load(src: &str) -> Result<Form, String> {
    let bytes = contract::compile(src).unwrap().encode();
    FormPlan::decode(&bytes)?.open((640, 480))
}

#[test]
fn seeded_markdown_is_scoped_to_editable_textareas() {
    let src = LETTER.replace("textarea value", r#"textarea markup="markdown" value"#);
    let result = load(&src);
    if cfg!(feature = "markdown") {
        let page = result.unwrap().stage().unwrap();
        assert!(!page.fields[0].markdown);
        assert!(page.fields[1].markdown);
        assert_eq!(page.fields[1].initial.as_ref(), "A walk by the river?");
    } else {
        assert!(result.is_err());
    }
    assert!(load(&src.replace("input=edit", "readonly=true")).is_err());
    assert!(load(&src.replace(r#""markdown""#, r#""none""#)).is_err());
    assert!(load(&src.replace(r#""markdown""#, "subject")).is_err());
}

#[test]
fn seeded_root_scroll_keeps_the_review_button_reachable() {
    let src = include_str!("../contact.contract");
    let plan = contract::compile(src).unwrap();
    let size = (420, 446);
    let mut form = FormPlan::decode(&plan.encode())
        .unwrap()
        .open(size)
        .unwrap();
    let first = form.stage().unwrap();
    assert_eq!(first.content_height, 446);
    assert_eq!(first.fields[0].area.h, 40);
    assert_eq!(first.fields[0].area.y, 168);
    let prompt = |page: &exact_windows_form::Page| {
        let label = page
            .labels
            .iter()
            .find(|l| l.text == "Enter guest count")
            .unwrap();
        (label.area, label.size)
    };
    assert_eq!(prompt(&first).0.y, first.buttons[0].area.y);
    assert_eq!(first.fields[2].area.y, first.fields[3].area.y);
    let guests = first.fields[2].field;
    let mut draft = Document::new(guests, first.revision, "").unwrap();
    assert!(!form.resize_scaled(size, 2.25).unwrap());
    assert!(form.present(first.painted).unwrap());
    let page = form.stage().unwrap();
    assert!(page.fields.iter().all(|f| f.area.h >= 54));
    assert!(page.fields[2].area.y < page.fields[3].area.y);
    let review = &page.buttons[0];
    assert!(review.area.y + review.area.h > 446);
    let (hint, size_px) = prompt(&page);
    assert!(hint.w >= 324 && hint.y + hint.h <= review.area.y);
    assert_eq!(size_px, 36.);
    let [banner, title, notice, email, ..] = &page.labels[..] else {
        panic!("missing reservation labels")
    };
    assert_eq!((banner.size, title.size, notice.size), (29.25, 63., 33.75));
    assert!(title.area.h >= 126 && notice.area.h >= 68);
    assert!(title.area.y + title.area.h <= notice.area.y);
    assert!(notice.area.y + notice.area.h <= email.area.y);
    for f in &page.fields {
        let label = page.labels.iter().find(|l| l.text == f.label).unwrap();
        assert_eq!(label.size, 31.5);
        assert!(label.area.h >= 45 && label.area.y + label.area.h <= f.area.y);
    }
    form.present(page.painted).unwrap();
    form.edit(draft.replace(0..0, "5").unwrap().unwrap())
        .unwrap();
    form.scroll_root(u32::MAX).unwrap();
    let bottom = form.stage().unwrap();
    let by = bottom.content_height - 446;
    assert!(by > 0);
    assert_eq!(bottom.fields[2].field, guests);
    assert_eq!(bottom.fields[0].area.y, page.fields[0].area.y - by);
    assert_eq!(bottom.labels[0].area.y, page.labels[0].area.y - by);
    let visible = &bottom.buttons[0];
    assert_eq!(visible.id, review.id);
    assert_eq!(visible.area.y, review.area.y - by);
    assert!(visible.area.y + visible.area.h <= 446);
    form.present(bottom.painted).unwrap();
    form.press(visible.id, bottom.revision).unwrap();
    let reviewed = form.stage().unwrap();
    assert!(reviewed
        .labels
        .iter()
        .any(|l| l.text == "Reviewing party of 5"));
    form.present(reviewed.painted).unwrap();
    assert!(form.resize_scaled(size, 1.).unwrap());
    let reset = form.stage().unwrap();
    assert_eq!(reset.fields[2].area, first.fields[2].area);
    assert_eq!(reset.fields[2].field, guests);
    form.present(reset.painted).unwrap();

    // A vertical scrollbar can take 17 DIPs from the minimum window.
    assert!(form.resize_scaled((403, 446), 1.45).unwrap());
    let narrow = form.stage().unwrap();
    let budget = narrow
        .labels
        .iter()
        .find(|l| l.text == "Budget per guest")
        .unwrap();
    assert!(budget.area.w >= 160);
    assert!(narrow.fields[2].area.y < narrow.fields[3].area.y);

    assert!(load(&src.replace(
        "column gap=10 padding=",
        "scroll height=150 gap=10 padding="
    ))
    .is_err());
    for wrong_height in ["height=220", "height=900"] {
        assert!(load(&src.replace("height=\"100%\"", wrong_height))
            .unwrap()
            .stage()
            .is_err());
    }
    assert!(load(&src.replace("height=40", "height=900"))
        .unwrap()
        .stage()
        .is_err());
}

#[cfg(feature = "apps")]
#[test]
fn seeded_large_fields_fit_each_preview() {
    #[cfg(windows)]
    let factory: windows::Win32::Graphics::DirectWrite::IDWriteFactory = unsafe {
        use windows::Win32::Graphics::DirectWrite::*;
        DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap()
    };
    let check = |plan: FormPlan| {
        let size = (420, 446);
        let mut form = plan.open(size).unwrap();
        let first = form.stage().unwrap();
        assert_eq!(first.content_height, 446, "{}", first.labels[0].text);
        form.present(first.painted).unwrap();
        for (client, scale) in [(size, 2.), (size, 2.25), ((403, 446), 2.25), (size, 1.)] {
            assert!(form.resize_scaled(client, scale).unwrap());
            let page = form.stage().unwrap();
            assert_eq!(first.fields.len(), page.fields.len());
            assert_eq!(first.labels.len(), page.labels.len());
            for (label, original) in page.labels.iter().zip(&first.labels) {
                assert_eq!(label.size, original.size * scale, "{}", label.text);
                assert!(label.area.h as f32 >= label.size, "{}", label.text);
                #[cfg(windows)]
                check_label(&factory, label).unwrap();
            }
            if scale == 2.25 && first.fields.iter().any(|f| f.secure) {
                let [name, code, notes] = &page.fields[..] else {
                    panic!("profile fields")
                };
                assert!(name.area.y + name.area.h <= code.area.y);
                assert!(code.secure && code.area.y + code.area.h <= notes.area.y);
                assert!(page.content_height > 446);
            }
            for (f, old) in page.fields.iter().zip(&first.fields) {
                assert_eq!(f.field, old.field);
                assert!(f.area.h as f32 >= 22. * scale + 4., "{}", f.label);
                if scale == 1. {
                    assert_eq!(f.area, old.area);
                }
            }
            form.present(page.painted).unwrap();
        }
    };
    check(FormPlan::profile().unwrap());
    let packing = include_str!("../packing.contract");
    for (src, url) in [
        (LETTER, "/"),
        (include_str!("../pickup.contract"), "/"),
        (include_str!("../journal.contract"), "/"),
        (packing, "/"),
        (packing, "/details"),
    ] {
        let bytes = contract::compile(src).unwrap().encode();
        let AppPlan::Form(plan) = AppPlan::decode(&bytes, url).unwrap() else {
            panic!("expected a form")
        };
        check(*plan);
    }
}

#[cfg(all(windows, feature = "apps"))]
fn check_label(
    factory: &windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    label: &exact_windows_form::Label,
) -> windows_core::Result<()> {
    use windows::Win32::Graphics::DirectWrite::*;
    let format = label.style().format(factory)?;
    let chars: Vec<_> = label.text.encode_utf16().collect();
    let width = label.area.w as f32;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        factory
            .CreateTextLayout(&chars, &format, width, 4096.)?
            .GetMetrics(&mut metrics)?;
    }
    assert!(
        metrics.width <= width,
        "{} needs {} DIPs, has {width}",
        label.text,
        metrics.width
    );
    if label.wrap {
        assert!(metrics.height <= label.area.h as f32 + 1., "{}", label.text);
    }
    Ok(())
}

#[test]
fn seeded_spelling_policy_is_fixed_when_the_field_mounts() {
    for (flag, enabled) in [
        ("true", true),
        ("false", false),
        (r#""true""#, true),
        (r#""false""#, false),
    ] {
        let source = LETTER.replace("spellcheck=true", &format!("spellcheck={flag}"));
        let page = load(&source).unwrap().stage().unwrap();
        assert!(!page.fields[0].spellcheck);
        assert_eq!(page.fields[1].spellcheck, enabled);
    }
    let dynamic = LETTER.replace("spellcheck=true", r#"spellcheck=(subject == "")"#);
    assert!(load(&dynamic).is_err_and(|e| e.contains("spellcheck")));
}

#[test]
fn seeded_read_only_fields_keep_their_value_without_an_input_action() {
    let src = LETTER.replace("input=rename", "readonly=true").replace(
        "value=body input=edit",
        r#"readonly=true value="Take 🦊 home""#,
    );
    let mut form = load(&src).unwrap();
    let page = form.stage().unwrap();
    let [title, body] = &page.fields[..] else {
        panic!("both fields must be mounted");
    };
    assert_eq!(&*title.initial, "Weekend plans");
    assert_eq!(&*body.initial, "Take 🦊 home");
    assert!(title.read_only && body.read_only);
    assert!(!body.spellcheck);
    form.present(page.painted).unwrap();
    for face in [title, body] {
        let mut draft = Document::new(face.field, page.revision, &face.initial).unwrap();
        let edit = draft.replace(0..1, "X").unwrap().unwrap();
        assert!(form.edit(edit).is_err_and(|e| e.contains("read-only")));
    }
    let plan = contract::compile(include_str!("../pickup.contract")).unwrap();
    let mut mixed = FormPlan::decode(&plan.encode())
        .unwrap()
        .open((420, 446))
        .unwrap();
    let page = mixed.stage().unwrap();
    let [code, directions, note] = &page.fields[..] else {
        panic!("missing pickup fields");
    };
    assert!(code.read_only && directions.read_only && !note.read_only);
    assert_eq!(&*code.initial, "FERN-204");
    let mut draft = Document::new(note.field, page.revision, "").unwrap();
    mixed.present(page.painted).unwrap();
    mixed
        .edit(draft.replace(0..0, &code.initial).unwrap().unwrap())
        .unwrap();
    assert_eq!(&*mixed.stage().unwrap().fields[0].initial, "FERN-204");
    let editable = LETTER.replace("input value=", "input readonly=false value=");
    assert!(!load(&editable).unwrap().stage().unwrap().fields[0].read_only);
}

#[test]
fn seeded_placeholder_is_separate_from_the_field_value() {
    let src = LETTER
        .replace("Weekend plans", "")
        .replace("A walk by the river?", "");
    let page = load(&src).unwrap().stage().unwrap();
    assert!(page.fields.iter().all(|field| field.initial.is_empty()));
    assert_eq!(
        page.fields[0].placeholder,
        Some(("Add a subject".into(), 0x246d63ff))
    );
    assert_eq!(
        page.fields[1].placeholder,
        Some(("Write a message".into(), 0x58697aff))
    );
    assert_eq!(page.fields[1].label, "Message");
    assert!(page.labels.iter().any(|item| item.text == "Empty message"));
    let dynamic = src.replace(r#"placeholder="Write a message""#, "placeholder=subject");
    assert!(load(&dynamic).is_err_and(|err| err.contains("placeholder")));
}

#[test]
fn seeded_keyboard_hints_do_not_filter_or_retarget_input() {
    let mut form = load(include_str!("../contact.contract")).unwrap();
    let page = form.stage().unwrap();
    let [email, phone, guests, amount] = &page.fields[..] else {
        panic!("expected four inputs");
    };
    let modes =
        |fields: &[exact_windows_form::Face]| fields.iter().map(|f| f.keyboard).collect::<Vec<_>>();
    let expected = [
        Keyboard::Email,
        Keyboard::Tel,
        Keyboard::Digits,
        Keyboard::Decimal,
    ]
    .map(Some);
    assert_eq!(modes(&page.fields), expected);
    assert_eq!(email.label, "Email address");
    assert_eq!(phone.label, "Phone number");
    assert_eq!(guests.label, "Guests");
    assert_eq!(amount.label, "Budget per guest");
    let mut doc = Document::new(guests.field, page.revision, "").unwrap();
    form.present(page.painted).unwrap();
    form.edit(doc.replace(0..0, "Two 🦊").unwrap().unwrap())
        .unwrap();
    let next = form.stage().unwrap();
    assert_eq!(modes(&next.fields), expected);
    assert!(next.labels.iter().any(|l| l.text == "Two 🦊"));
}

#[test]
fn keyboard_hints_apply_only_to_the_named_field() {
    for (mode, hint) in [
        ("text", Keyboard::Text),
        ("uRL", Keyboard::Url),
        ("search", Keyboard::Search),
        ("number", Keyboard::Digits),
    ] {
        let src = LETTER.replace(
            "textarea value",
            &format!(r#"textarea inputmode="{mode}" value"#),
        );
        let page = load(&src).unwrap().stage().unwrap();
        assert_eq!(page.fields[0].keyboard, None);
        assert_eq!(page.fields[1].keyboard, Some(hint));
    }
}

#[test]
fn seeded_compiled_form_mounts_its_own_fields_and_initial_text() {
    let bytes = contract::compile(LETTER).unwrap().encode();
    let AppPlan::Form(plan) = AppPlan::decode(&bytes, "/").unwrap() else {
        panic!("expected native editing");
    };
    let mut form = plan.open((640, 480)).unwrap();
    let page = form.stage().unwrap();
    let [title, body] = &page.fields[..] else {
        panic!("the supplied plan has two fields");
    };
    assert_eq!(title.label, "Subject");
    assert!(!title.multiline);
    assert_eq!(title.max_length, Some(80));
    assert_eq!(body.label, "Message");
    assert!(body.multiline);
    assert_eq!(&*title.initial, "Weekend plans");
    assert_eq!(&*body.initial, "A walk by the river?");
    let mut draft = Document::new(title.field, page.revision, &title.initial).unwrap();
    form.present(page.painted).unwrap();
    form.edit(draft.replace(8..13, "walk 🦊").unwrap().unwrap())
        .unwrap();
    let next = form.stage().unwrap();
    assert!(next.labels.iter().any(|l| l.text == "Weekend walk 🦊"));

    form.present(next.painted).unwrap();
    assert!(form.resize_scaled((403, 446), 2.25).unwrap());
    let large = form.stage().unwrap();
    form.present(large.painted).unwrap();
    let long = "Wide ".repeat(16);
    form.edit(draft.replace(0..draft.units(), &long).unwrap().unwrap())
        .unwrap();
    let updated = form.stage().unwrap();
    assert!(updated.labels.iter().any(|l| l.text == long && !l.wrap));
    assert_eq!(updated.fields[0].area, large.fields[0].area);
    assert_eq!(updated.fields[1].area, large.fields[1].area);
    assert_eq!(updated.content_height, large.content_height);
}

#[test]
fn seeded_label_roles_are_distinct_from_transparent_text() {
    let page = load(LETTER).unwrap().stage().unwrap();
    assert!(page.labels.iter().all(|label| label.color & 255 != 0));
    let clear = LETTER.replace("-exact-label", "#00000000");
    let page = load(&clear).unwrap().stage().unwrap();
    assert!(page
        .labels
        .iter()
        .any(|label| label.text == "Subject" && label.color == 0));

    let plan = contract::compile(include_str!("../contact.contract")).unwrap();
    let small = FormPlan::decode(&plan.encode())
        .unwrap()
        .open((420, 446))
        .unwrap();
    let page = small.stage().unwrap();
    assert!(page.labels.iter().all(|l| l.area.y + l.area.h <= 446));
}

#[test]
fn mount_count_and_dimensions_follow_the_plan() {
    let note = include_str!("../../tests/edit.contract");
    let first = load(note).unwrap().stage().unwrap();
    assert_eq!(first.fields.len(), 1);
    assert_eq!(first.fields[0].label, "Note");
    assert!(first.fields[0].initial.is_empty());

    let oversized = note.replace("height=38", "height=900");
    let form = load(&oversized).unwrap();
    assert!(form.stage().is_err_and(|e| e.contains("inside the window")));
}

#[test]
fn seeded_plans_that_can_diverge_from_a_live_control_are_refused() {
    for (from, to, reason) in [
        (
            "input value=",
            r#"input inputmode="none" value="#,
            "inputmode",
        ),
        (
            "input value=",
            r#"input inputmode="bogus" value="#,
            "inputmode",
        ),
        (
            "input value=",
            r#"input inputmode=(body == "" ? "email" : "tel") value="#,
            "constant inputmode",
        ),
        ("body = value", "body = \"locked\"", "own state"),
        ("input=edit", "input=rename", "own state"),
        (
            "value=body input=edit",
            "value=subject input=rename",
            "distinct",
        ),
        (
            "maxlength=80",
            "maxlength=(body == \"\" ? 40 : 80)",
            "Maxlength",
        ),
        ("height=42", "height=(body == \"\" ? 38 : 42)", "layout"),
        (
            "input value=",
            "input type=\"password\" value=",
            "plain text",
        ),
        ("input value=", "input readonly=true value=", "read-only"),
        (
            "input=rename",
            r#"readonly=(body == "")"#,
            "constant readonly",
        ),
        (
            "value=subject input=rename",
            "readonly=true value=body",
            "distinct",
        ),
        (
            "value=subject input=rename",
            r#"readonly=true value=(body + "!")"#,
            "state slot",
        ),
        ("value=subject", r#"value="literal""#, "state slot"),
        ("input value=", "input disabled=true value=", "Disabled"),
        (
            "textarea value",
            "if subject != \"\":\n        textarea value",
            "region",
        ),
        (
            "text subject",
            "button press=rename(\"again\"):\n        text subject",
            "only views",
        ),
    ] {
        let bytes = contract::compile(&LETTER.replace(from, to))
            .unwrap()
            .encode();
        match FormPlan::decode(&bytes) {
            Err(message) => assert!(
                message.to_lowercase().contains(&reason.to_lowercase()),
                "{to}: {message}"
            ),
            Ok(_) => panic!("accepted {to}"),
        }
    }
    assert!(FormPlan::decode(b"not a plan").is_err());
    let empty = "component App:\n  view:\n    text \"Hello\"\n";
    assert!(load(empty).is_err_and(|e| e.contains("textarea")));
}

#[test]
fn seeded_submit_cannot_overwrite_an_editor_even_on_a_later_field() {
    let source = include_str!("../contact.contract");
    load(source).expect("a review can read the draft");
    let readonly = source.replace("input=address", "readonly=true");
    load(&readonly).unwrap();
    let changed = readonly.replace("reviewed = guests", "email = guests");
    assert!(load(&changed).is_err_and(|err| err.contains("submit")));
    for write in ["guests = \"\"", "amount = guests", "email = guests"] {
        let bad = source.replace(
            "reviewed = guests",
            &format!("reviewed = guests\n    {write}"),
        );
        assert!(
            load(&bad).is_err_and(|err| err.contains("submit")),
            "{write}"
        );
    }
}

#[test]
fn seeded_enter_reads_the_draft_between_edits_while_paint_waits() {
    let mut form = load(include_str!("../contact.contract")).unwrap();
    let page = form.stage().unwrap();
    let shown = page.revision;
    assert_eq!(
        page.fields.iter().map(|f| f.submit).collect::<Vec<_>>(),
        [false, false, true, false]
    );
    let field = page.fields[2].field;
    let mut doc = Document::new(field, shown, "").unwrap();
    assert!(form.submit(field, shown, 0).is_err());
    form.present(page.painted).unwrap();
    assert!(form.submit(page.fields[1].field, shown, 0).is_err());
    assert!(form.submit(field, shown + 1, 0).is_err());
    let mut foreign = field;
    foreign.generation += 1;
    assert!(form.submit(foreign, shown, 0).is_err());
    form.edit(doc.replace(0..0, "4").unwrap().unwrap()).unwrap();
    let pending = form.stage().unwrap();
    assert!(form.submit(field, shown, 0).is_err());
    form.submit(field, shown, 1).unwrap();
    form.edit(doc.replace(0..1, "5").unwrap().unwrap()).unwrap();
    assert!(form.submit(field, shown, 1).is_err());
    assert!(form.present(pending.painted).unwrap());
    let page = form.stage().unwrap();
    let label = |text| page.labels.iter().any(|l| l.text == text);
    assert!(label("Reviewing party of 4"));
    assert!(label("5"));
    form.present(page.painted).unwrap();
    form.submit(field, page.revision, 2).unwrap();
    assert!(form
        .stage()
        .unwrap()
        .labels
        .iter()
        .any(|l| l.text == "Reviewing party of 5"));
}

#[test]
fn seeded_button_reads_the_draft_but_cannot_replace_it() {
    let src = include_str!("../contact.contract");
    let mut form = load(src).unwrap();
    let page = form.stage().unwrap();
    let shown = page.revision;
    let [button] = &page.buttons[..] else {
        panic!("one review button")
    };
    assert_eq!(button.caption, "Review");
    assert_eq!(button.index, 4);
    assert!(!page.labels.iter().any(|l| l.text == "Review"));
    let id = button.id;
    let mut doc = Document::new(page.fields[2].field, shown, "").unwrap();
    assert!(form.press(id, shown).is_err());
    form.present(page.painted).unwrap();
    assert!(form.press(id, shown + 1).is_err());
    let mut stale = id;
    stale.generation += 1;
    assert!(form.press(stale, shown).is_err());
    stale = id;
    stale.node = page.fields[0].field.node;
    assert!(form.press(stale, shown).is_err());
    form.edit(doc.replace(0..0, "4").unwrap().unwrap()).unwrap();
    let pending = form.stage().unwrap();
    form.press(id, shown).unwrap();
    form.edit(doc.replace(1..1, "5").unwrap().unwrap()).unwrap();
    assert!(form.present(pending.painted).unwrap());
    let page = form.stage().unwrap();
    assert!(page.labels.iter().any(|l| l.text == "Reviewing party of 4"));
    assert!(page.labels.iter().any(|l| l.text == "45"));
    assert_eq!(page.buttons[0].id, id);
}

#[test]
fn seeded_buttons_require_a_fixed_caption_and_a_local_action() {
    let src = include_str!("../contact.contract").replace(" submit=review", "");
    for (from, to, reason) in [
        ("reviewed = guests", "guests = amount", "live field"),
        ("press=review", "press=count(\"2\")", "without arguments"),
        ("press=review", "disabled=true press=review", "button"),
        ("\"Review\" press", "guests press", "caption"),
        ("width=\"6rem\"", "width=10", "inside the window"),
        (
            "width=\"6rem\"",
            "background-color=\"#123456\" width=\"6rem\"",
            "button",
        ),
    ] {
        match load(&src.replace(from, to)).and_then(|f| f.stage()) {
            Err(message) => assert!(message.contains(reason), "{to}: {message}"),
            Ok(_) => panic!("accepted {to}"),
        }
    }
}

#[test]
fn seeded_same_caption_buttons_before_and_after_fields_keep_distinct_actions() {
    let src = include_str!("../contact.contract")
        .replace("  action review:", "  action clear:\n    reviewed = \"\"\n  action review:")
        .replace("      text \"Dinner reservation\"", "      button \"Review\" press=clear width=96 height=36\n      text \"Dinner reservation\"")
        .replace("  state guests = \"\"", "  state guests = \"7\"");
    let mut form = load(&src).unwrap();
    let page = form.stage().unwrap();
    let [first, last] = &page.buttons[..] else {
        panic!("two buttons")
    };
    assert_eq!((first.index, last.index), (0, 5));
    let shown = page.revision;
    form.present(page.painted).unwrap();
    form.press(last.id, shown).unwrap();
    let page = form.stage().unwrap();
    assert!(page.labels.iter().any(|l| l.text == "Reviewing party of 7"));
    form.present(page.painted).unwrap();
    form.press(first.id, shown).unwrap();
    let page = form.stage().unwrap();
    assert!(page
        .labels
        .iter()
        .any(|l| l.text.contains("PRIVATE PREVIEW")));
    assert!(load(&src.replace(
        "reviewed = \"\"\n  action review",
        "amount = \"\"\n  action review"
    ))
    .is_err_and(|err| err.contains("live field")));
}

#[test]
fn seeded_one_runner_checks_every_plan_before_launch() {
    use exact_windows::{Display, Input};

    let compile = |s: &str| contract::compile(s).unwrap().encode();
    let reading = compile(include_str!("../../tests/reading-list.contract"));
    let AppPlan::Display(plan) = AppPlan::decode(&reading, "/read/navigation").unwrap() else {
        panic!("expected the routed display")
    };
    let mut display = Display::open(&plan, (640, 480), 96, || {}).unwrap();
    display.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    assert_eq!(
        display.host.text("heading").as_deref(),
        Some("Navigate by keyboard")
    );

    let letter = compile(LETTER);
    assert!(AppPlan::decode(&letter, "/read/navigation").is_err());
    assert!(AppPlan::decode(&letter[..letter.len() / 2], "/").is_err());
    let profile = compile(include_str!("../app.contract"));
    assert!(AppPlan::decode(&profile, "/").is_err_and(|e| e.contains("plain text")));
    let image = compile("component Cover:\n  view:\n    image \"book.png\" aria-label=\"Book\"\n");
    assert!(AppPlan::decode(&image, "/").is_err_and(|e| e.contains("Image")));
    let inactive = compile(
        r#"routes nav:
  home "/":
    edit "/edit"
component Draft:
  state name = ""
  action rename(v: string):
    name = v
  view:
    column:
      text "Home"
      if top(nav).name == "edit":
        input value=name input=rename aria-label="Name"
"#,
    );
    #[cfg(not(feature = "apps"))]
    assert!(AppPlan::decode(&inactive, "/").is_err_and(|e| e.contains("fixed form")));
    #[cfg(feature = "apps")]
    {
        let AppPlan::Form(plan) = AppPlan::decode(&inactive, "/").unwrap() else {
            panic!("an inactive editor still selects the form")
        };
        let home = plan.open((640, 480)).unwrap().stage().unwrap();
        assert!(home.fields.is_empty());
    }
}

#[test]
fn seeded_route_requires_the_app_runner_and_stable_fields() {
    let src = include_str!("../journal.contract");
    let bytes = contract::compile(src).unwrap().encode();
    assert!(FormPlan::decode(&bytes).is_err());
    #[cfg(not(feature = "apps"))]
    assert!(AppPlan::decode(&bytes, "/").is_err());
    #[cfg(feature = "apps")]
    {
        let bad = src.replace("nav = push", "notes = place\n    nav = push");
        let bad = contract::compile(&bad).unwrap().encode();
        assert!(AppPlan::decode(&bad, "/stop/Bay").is_err_and(|e| e.contains("live field")));
    }
}

#[cfg(feature = "apps")]
#[test]
fn seeded_route_keeps_the_draft_through_submit_press_and_back() {
    let bytes = contract::compile(include_str!("../journal.contract"))
        .unwrap()
        .encode();
    let AppPlan::Form(plan) = AppPlan::decode(&bytes, "/stop/Bay").unwrap() else {
        panic!("a routed editor needs a form")
    };
    let mut form = plan.open((640, 480)).unwrap();
    let page = form.stage().unwrap();
    assert!(page.labels.iter().any(|l| l.text == "Bay"));
    let field = page.fields[0].field;
    let button = page.buttons[0].id;
    let shown = page.revision;
    let mut draft = Document::new(field, shown, "").unwrap();
    form.present(page.painted).unwrap();
    form.edit(draft.replace(0..0, "Lake 🦊").unwrap().unwrap())
        .unwrap();
    let pending = form.stage().unwrap();
    form.submit(field, shown, 1).unwrap();
    form.edit(draft.replace(5..7, "view").unwrap().unwrap())
        .unwrap();
    assert!(form.present(pending.painted).unwrap());
    let check = |form: &mut Form, heading: &str| {
        let page = form.stage().unwrap();
        assert_eq!(page.fields[0].field, field);
        assert_eq!(page.buttons[0].id, button);
        assert_eq!(page.labels[1].text, heading);
        assert!(!form.present(page.painted).unwrap());
    };
    check(&mut form, "Lake 🦊");
    form.press(button, shown).unwrap();
    check(&mut form, "Lake view");
    form.back().unwrap();
    check(&mut form, "Lake 🦊");
    form.back().unwrap();
    check(&mut form, "Bay");
    form.edit(draft.replace(4..9, "side").unwrap().unwrap())
        .unwrap();
    let pending = form.stage().unwrap();
    form.submit(field, shown, 3).unwrap();
    assert!(form.present(pending.painted).unwrap());
    check(&mut form, "Lakeside");

    // Slashes and dot segments have special meaning in a path.
    for name in ["A/B & C+#4", "..", ""] {
        form.edit(draft.replace(0..draft.units(), name).unwrap().unwrap())
            .unwrap();
        let pending = form.stage().unwrap();
        form.submit(field, shown, draft.revision()).unwrap();
        assert!(form.present(pending.painted).unwrap());
        let expected = if name.is_empty() {
            "Trip overview"
        } else {
            name
        };
        check(&mut form, expected);
    }
}

#[cfg(feature = "apps")]
#[test]
fn seeded_conditional_fields_keep_only_the_current_mount() {
    let bytes = contract::compile(include_str!("../packing.contract"))
        .unwrap()
        .encode();
    assert!(FormPlan::decode(&bytes).is_err());
    let AppPlan::Form(plan) = AppPlan::decode(&bytes, "/").unwrap() else {
        panic!("expected a form")
    };
    let mut form = plan.open((420, 446)).unwrap();
    let page = form.stage().unwrap();
    let [destination, notes] = &page.fields[..] else {
        panic!("expected two fields")
    };
    let first = page.revision;
    let mut draft = Document::new(notes.field, first, "").unwrap();
    let show = page.buttons[0].id;
    assert_eq!(page.buttons[0].index, 1);
    form.present(page.painted).unwrap();

    form.edit(draft.replace(0..0, "🦊").unwrap().unwrap())
        .unwrap();
    let pending = form.stage().unwrap();
    form.press(show, first).unwrap();
    assert!(form.press(show, first).is_err());
    assert!(form.present(pending.painted).unwrap());
    let page = form.stage().unwrap();
    let [before, reminder, after] = &page.fields[..] else {
        panic!("missing reminder")
    };
    assert_eq!(before.field, destination.field);
    assert_eq!(after.field, notes.field);
    assert_eq!(page.buttons[0].index, 2);
    assert_eq!(&*reminder.initial, "Bring water");
    let detail = page.revision;
    let hide = page.buttons[0].id;
    let mut extra = Document::new(reminder.field, detail, &reminder.initial).unwrap();
    form.present(page.painted).unwrap();
    assert!(form.press(hide, first).is_err());
    form.edit(extra.replace(6..11, "tea").unwrap().unwrap())
        .unwrap();
    let held = form.stage().unwrap();
    form.submit(reminder.field, detail, 1).unwrap();
    let late = extra.replace(0..0, "!").unwrap().unwrap();
    assert!(form.edit(late.clone()).is_err());
    assert!(form.press(hide, detail).is_err());
    assert!(form.present(held.painted).unwrap());

    let page = form.stage().unwrap();
    assert_eq!(page.fields.len(), 2);
    assert_ne!(page.buttons[0].id, show);
    assert_eq!(page.fields[1].field, notes.field);
    form.present(page.painted).unwrap();
    form.edit(draft.replace(2..2, " map").unwrap().unwrap())
        .unwrap();
    let pending = form.stage().unwrap();
    form.submit(destination.field, first, 0).unwrap();
    assert!(form.present(pending.painted).unwrap());
    let page = form.stage().unwrap();
    let fresh = &page.fields[1];
    assert_ne!(fresh.field, reminder.field);
    assert_eq!(&*fresh.initial, "Bring tea");
    assert_eq!(page.fields[2].field, notes.field);
    assert!(form.submit(fresh.field, page.revision, 0).is_err());
    form.present(page.painted).unwrap();
    assert!(form.edit(late).is_err());
    assert!(form.submit(fresh.field, detail, 0).is_err());
    let mut input = Document::new(fresh.field, page.revision, &fresh.initial).unwrap();
    form.edit(input.replace(6..9, "juice").unwrap().unwrap())
        .unwrap();
    form.back().unwrap();
    assert!(form.submit(fresh.field, page.revision, 1).is_err());
}

#[cfg(feature = "apps")]
#[test]
fn seeded_conditional_admission_checks_inactive_controls() {
    let src = include_str!("../packing.contract");
    for (from, to, reason) in [
        (
            "value=reminder",
            "type=\"password\" value=reminder",
            "plain text",
        ),
        (
            "value=reminder input=edit",
            "value=notes input=write",
            "distinct",
        ),
        ("nav = back(nav)", "reminder = destination", "live field"),
        (
            "button \"Hide reminder\"",
            "for name in [\"one\", \"two\"] key=name:\n          button \"Hide reminder\"",
            "region",
        ),
    ] {
        let bytes = contract::compile(&src.replace(from, to)).unwrap().encode();
        assert!(
            AppPlan::decode(&bytes, "/").is_err_and(|e| e.contains(reason)),
            "{to}"
        );
    }
}

#[cfg(feature = "apps")]
#[test]
fn seeded_conditional_mount_follows_input_while_a_frame_is_held() {
    let src = LETTER.replace(
        "      textarea",
        "      if subject != \"\":\n        textarea",
    );
    let bytes = contract::compile(&src).unwrap().encode();
    let AppPlan::Form(plan) = AppPlan::decode(&bytes, "/").unwrap() else {
        panic!("expected fields")
    };
    let mut form = plan.open((640, 480)).unwrap();
    let first = form.stage().unwrap();
    let title = &first.fields[0];
    let body = &first.fields[1];
    let mut input = Document::new(title.field, first.revision, &title.initial).unwrap();
    let mut message = Document::new(body.field, first.revision, &body.initial).unwrap();
    form.present(first.painted).unwrap();
    form.edit(
        message
            .replace(0..message.units(), "Saved ✉")
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let held = form.stage().unwrap();
    form.edit(input.replace(0..input.units(), "").unwrap().unwrap())
        .unwrap();
    assert!(form
        .edit(message.replace(0..0, "stale").unwrap().unwrap())
        .is_err());
    form.edit(input.replace(0..0, "New title").unwrap().unwrap())
        .unwrap();
    assert!(form.present(held.painted).unwrap());
    let new = form.stage().unwrap();
    assert_eq!(title.field, new.fields[0].field);
    assert_ne!(body.field, new.fields[1].field);
    assert_eq!(&*new.fields[1].initial, "Saved ✉");
}

#[cfg(feature = "apps")]
#[test]
fn seeded_conditional_deep_link_visits_the_reminder_once() {
    let plan = contract::compile(include_str!("../packing.contract")).unwrap();
    let AppPlan::Form(plan) = AppPlan::decode(&plan.encode(), "/details").unwrap() else {
        panic!("expected fields")
    };
    let mut form = plan.open((640, 480)).unwrap();
    let page = form.stage().unwrap();
    assert_eq!(page.buttons[0].caption, "Hide reminder");
    let shown = page.revision;
    form.present(page.painted).unwrap();
    form.submit(page.fields[0].field, shown, 0).unwrap();
    let detail = form.stage().unwrap();
    form.present(detail.painted).unwrap();
    form.press(detail.buttons[0].id, detail.revision).unwrap();
    assert_eq!(form.stage().unwrap().buttons[0].caption, "Show reminder");
}

#[cfg(feature = "apps")]
#[test]
fn seeded_inactive_input_rejects_line_breaks_before_the_first_edit() {
    let src = include_str!("../packing.contract");
    let open = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let AppPlan::Form(plan) = AppPlan::decode(&plan.encode(), "/")? else {
            panic!("expected fields")
        };
        plan.open((420, 446))
    };
    for bad in [
        src.replace("Bring water", r"Bring\nwater"),
        src.replace(r#""Bring water""#, r#""Bring" + "\nwater""#),
        src.replace(
            "value=reminder input=edit submit=hide",
            r#"readonly=true value="Bring\u{000d}water""#,
        ),
    ] {
        assert!(open(&bad).is_err_and(|e| e.contains("single-line")));
    }
    let valid = src
        .replace(r#""Bring water""#, r#""Bring " + "water""#)
        .replace(r#"notes = """#, r#"notes = "Tea\nCoffee""#);
    let mut form = open(&valid).unwrap();
    let page = form.stage().unwrap();
    assert_eq!(&*page.fields[1].initial, "Tea\nCoffee");
    let show = page.buttons[0].id;
    let shown = page.revision;
    form.present(page.painted).unwrap();
    form.press(show, shown).unwrap();
    assert_eq!(&*form.stage().unwrap().fields[1].initial, "Bring water");
}
