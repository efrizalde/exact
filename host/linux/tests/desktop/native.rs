use super::*;

#[test]
fn seeded_empty_accessible_labels_share_their_storage() {
    let a = content::label_value("");
    let b = content::label_value("");
    let first = a.get::<&str>().unwrap();
    let second = b.get::<&str>().unwrap();
    assert_eq!((first, second), ("", ""));
    assert_eq!(first.as_ptr(), second.as_ptr());
    let named = content::label_value("東");
    assert_eq!(named.get::<&str>().unwrap(), "東");
}

#[test]
fn seeded_wheel_waits_for_rows_and_ignores_surface_input() {
    use gdk::ScrollUnit::{Surface, Wheel};
    let active = [(Surface, false), (Wheel, false)];
    assert!(wheel_step(0, active.into_iter()));
    assert!(!wheel_step(
        0,
        [(Wheel, true), (Surface, false)].into_iter()
    ));
    assert!(!wheel_step(0, std::iter::empty()));
    assert!(!wheel_step(1, active.into_iter()));
    assert!(!wheel_step(-1, active.into_iter()));
}

#[test]
fn seeded_button_fill_keeps_theme_motion_off_authored_colors() {
    let mut css = String::new();
    push_fill(&mut css, Kind::Pressable, 0x1262bbff);
    assert_eq!(css, "background: #1262bbff; transition: none;");
    css.clear();
    push_fill(&mut css, Kind::Button, 0x1262bbff);
    assert_eq!(css, "background: #1262bbff;");
}

#[test]
fn seeded_insets_skip_empty_edges_and_keep_paint_order() {
    let mut css = String::from("border-radius: 4px;");
    let mut paint = exact_scene::Paint {
        top_light: 0xff0000ff,
        right: 2.,
        right_light: 0x8800ff00,
        ..Default::default()
    };
    push_insets(&mut css, &paint);
    assert_eq!(css, "border-radius: 4px;");

    paint.top = 1.5;
    push_insets(&mut css, &paint);
    assert_eq!(
        css,
        "border-radius: 4px;box-shadow: inset 0px 1.5px 0 #ff0000ff;"
    );

    css.clear();
    paint.right_light = 0x8800ff80;
    paint.bottom = 3.;
    paint.bottom_light = 0xffff00ff;
    paint.left = 4.;
    paint.left_light = 0x00ff00ff;
    push_insets(&mut css, &paint);
    assert_eq!(
        css,
        "box-shadow: inset 0px 1.5px 0 #ff0000ff, inset -2px 0px 0 #8800ff80, \
         inset 0px -3px 0 #ffff00ff, inset 4px 0px 0 #00ff00ff;"
    );
}

#[test]
fn seeded_secret_and_literal_fields_override_word_completion() {
    let mut meta = exact_core_engine::TerminalNodeMeta {
        preferences: Some(Box::new(exact_core_engine::FieldPreferences {
            autocorrect: Some("on".into()),
            spellcheck: Some(true),
            ..Default::default()
        })),
        ..Default::default()
    };
    assert_eq!(
        field_hints(&meta).1,
        InputHints::SPELLCHECK | InputHints::WORD_COMPLETION
    );
    meta.preferences.as_mut().unwrap().text_replacement = Some(false);
    assert_eq!(field_hints(&meta).1, InputHints::SPELLCHECK);
    meta.preferences.as_mut().unwrap().text_replacement = None;
    meta.secure = true;
    assert_eq!(
        field_hints(&meta),
        (
            InputPurpose::Password,
            InputHints::PRIVATE | InputHints::NO_SPELLCHECK
        )
    );
}

#[test]
fn seeded_activation_only_advances_a_pending_frame_source() {
    use glib::{source::timeout_source_new, ControlFlow, Priority};
    use std::time::Duration;
    for (name, priority, remaining, advance) in [
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 16000, true),
        (Some("[gtk] gdk_frame_clock_flush_idle"), 1, 8000, true),
        (Some("[gtk] gdk_frame_clock_flush_idle"), 120, 8000, false),
        (Some("other work"), 120, 16000, false),
        (None, 120, 16000, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, -1, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 0, false),
        (Some("[gtk] gdk_frame_clock_paint_idle"), 120, 34000, false),
    ] {
        let source = timeout_source_new(
            Duration::from_secs(1),
            name,
            Priority::from(priority),
            || ControlFlow::Break,
        );
        let old = source.ready_time();
        advance_frame(&source, old - remaining, 16667);
        assert_eq!(
            source.ready_time(),
            if advance { 0 } else { old },
            "{name:?} {priority} {remaining}"
        );
    }
}

#[test]
fn seeded_activation_accepts_one_idle_period_after_a_fast_refresh() {
    use glib::{source::timeout_source_new, ControlFlow, Priority};
    use std::time::Duration;
    for (interval, remaining, advance) in [
        (8333, 21428, true),
        (8333, 25000, true),
        (8333, 25001, false),
        (4167, 20835, false),
        (16667, 33335, false),
        (20000, 40000, true),
        (0, 1, false),
        (-1, 1, false),
    ] {
        let source = timeout_source_new(
            Duration::from_secs(1),
            Some("[gtk] gdk_frame_clock_paint_idle"),
            Priority::from(120),
            || ControlFlow::Break,
        );
        let old = source.ready_time();
        advance_frame(&source, old - remaining, interval);
        assert_eq!(
            source.ready_time(),
            if advance { 0 } else { old },
            "{interval} {remaining}"
        );
    }
}

#[cfg(feature = "glass-trial")]
#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_sticky_glass_replaces_sharp_ink_inside_the_corner_clip() {
    use cairo::{Context, Format, ImageSurface};
    use glass::Surface::{Heading, Plain, Section};
    use graphene::Rect;
    let owner = glib::Object::new::<Group>();
    let header = glib::Object::new::<Group>();
    let glass = Heading(Some([24., 0., 0., 0.]));
    for x in (0..160).step_by(8) {
        let stripe = glib::Object::new::<Group>();
        stripe.set_size_request(4, 100);
        let mut ink = Background::default();
        ink.apply(&stripe, "background: black;".into());
        owner.put(&stripe, x.into(), 0.);
    }
    header.set_size_request(128, 64);
    owner.put(&header, 16., 16.);
    let window = Window::builder().child(&owner).build();
    window.present();
    let capture = |base, style| {
        owner.imp().surface.set(base);
        header.imp().surface.set(style);
        owner.allocate(160, 100, -1, None);
        let frame = gtk4::Snapshot::new();
        frame.append_color(&gdk::RGBA::WHITE, &Rect::new(0., 0., 160., 100.));
        owner.imp().snapshot(&frame);
        let image = ImageSurface::create(Format::ARgb32, 160, 100).unwrap();
        frame
            .to_node()
            .unwrap()
            .draw(&Context::new(&image).unwrap());
        let at = |x: usize, y: usize| {
            let offset = y * image.stride() as usize + 4 * x;
            let mut word = [0; 4];
            image
                .with_data(|data| word.copy_from_slice(&data[offset..offset + 4]))
                .unwrap();
            u32::from_ne_bytes(word).to_be_bytes()[1]
        };
        [at(81, 45), at(85, 45), at(17, 17), at(137, 17), at(81, 89)]
    };
    let white = Section(0xffffffff);
    let [ink, gap, round, square, below] = capture(white, glass);
    assert!(
        ink > 75 && gap < 180 && ink.abs_diff(gap) < 35,
        "{ink}, {gap}"
    );
    assert_eq!((round, below), (0, 0));
    assert!(square > 75);
    assert_eq!(capture(Section(0x000000ff), glass), [0; 5]);
    let sharp = [0, 255, 0, 0, 0];
    assert_eq!(capture(Plain, glass), sharp);
    assert_eq!(capture(white, Heading(None)), sharp);
    let first = owner.first_child().and_downcast::<Group>().unwrap();
    first.imp().surface.set(glass);
    assert_eq!(capture(white, glass), sharp);
    first.imp().surface.set(Plain);
    header.set_visible(false);
    assert_eq!(capture(white, glass), sharp);
    header.set_visible(true);
    owner.move_(&header, 16., 56.);
    let moved = capture(white, glass);
    assert_eq!(&moved[..4], &sharp[..4]);
    assert!(moved[4] > 75);
    owner.move_(&header, 16., 16.);
    header.set_opacity(0.5);
    assert_eq!(capture(white, glass), sharp);
    header.set_opacity(1.);
    header.set_size_request(5600, 64);
    assert_eq!(capture(white, glass), sharp);
    window.close();
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_dialog_height_uses_the_message_at_its_displayed_width() {
    let popup = Fixed::new();
    let content = dialog_content(&popup);
    let message = Label::new(Some("Save this note on this device?"));
    message.set_wrap(true);
    message.set_wrap_mode(pango::WrapMode::WordChar);
    message.set_max_width_chars(1);
    let width = 300;
    let height = message.measure(gtk4::Orientation::Vertical, width).1;
    message.set_size_request(width, height);
    content.set_size_request(width, height);
    let natural = || content.measure(gtk4::Orientation::Vertical, width).1;
    let expected = natural();
    popup.put(&message, 0., 0.);
    assert_eq!(natural(), expected);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_dialog_widgets_wait_for_a_modal_frame() {
    let root = gtk4::Overlay::new();
    let page = ScrolledWindow::new();
    root.set_child(Some(&page));
    let dialog = DialogSlot::new(&root);
    let marker = Label::new(Some("Overlay"));
    root.add_overlay(&marker);
    let hidden = gtk4::AccessibleState::Hidden;
    page.reset_state(hidden);
    assert!(dialog.display(&page, false).is_none());
    assert!(!dialog.is_open());
    assert_eq!(page.next_sibling(), Some(marker.clone().upcast()));
    assert!(page.is_sensitive());

    assert!(!gtk4::test_accessible_has_state(&page, hidden));
    let first = dialog.display(&page, true).unwrap();
    assert!(gtk4::test_accessible_has_state(&page, hidden));
    assert!(dialog.is_open());
    assert!(!page.is_sensitive());
    assert_eq!(first.card.accessible_role(), Ar::Dialog);
    assert_eq!(page.next_sibling(), Some(first.card.clone().upcast()));
    assert_eq!(first.card.next_sibling(), Some(marker.upcast()));
    assert_eq!(dialog.popup(), &first.popup);
    assert_eq!(dialog.display(&page, true).unwrap().card, first.card);

    assert!(dialog.display(&page, false).is_none());
    assert!(page.is_sensitive());
    assert!(!dialog.is_open());
    assert_eq!(dialog.display(&page, true).unwrap().popup, first.popup);
    assert!(!page.is_sensitive());

    root.set_visible(false);
    assert!(dialog.display(&page, false).is_none());
    root.set_visible(true);
    assert!(!dialog.is_open());
    assert!(page.is_sensitive());
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_pressable_class_supplies_its_own_css_name() {
    let button = glib::Object::new::<Pressable>();
    assert_eq!(button.css_name().as_str(), "exact-pressable");
    assert_eq!(button.accessible_role(), Ar::Button);
    assert_eq!(Button::new().css_name().as_str(), "button");
}

impl Native {
    pub(in crate::desktop) fn caption_attributes(&self) -> pango::AttrList {
        let button = self.widget.downcast_ref::<Pressable>().unwrap();
        button.imp().caption.borrow().as_ref().unwrap().1.clone()
    }
}
