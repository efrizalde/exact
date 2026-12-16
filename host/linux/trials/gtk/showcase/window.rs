use super::*;

fn page(stack: &Stack, id: &str, title: &str) -> gtk4::Box {
    let content = column(18);
    content.set_margin_start(32);
    content.set_margin_end(32);
    content.set_margin_top(22);
    content.set_margin_bottom(28);
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .child(&content)
        .build();
    stack.add_titled(&scroll, Some(id), title);
    content
}

pub fn create(
    input: UnboundedSender<Event>,
    leaves: frames::Leaves,
) -> Result<(Window, Pages), String> {
    let root = column(0);
    root.add_css_class("showcase");
    let window = Window::builder()
        .title("Exact3 Showcase")
        .default_width(780)
        .default_height(780)
        .child(&root)
        .build();
    let css = gtk4::CssProvider::new();
    css.load_from_string(r#"
.showcase { background: @theme_bg_color; }
.showcase .mast { padding: 20px 32px; }
.showcase .lead { font-size: 18px; font-weight: 700; }
.showcase .number { font-size: 23px; font-weight: 700; font-feature-settings: "tnum"; }
.showcase .sheet { background: @theme_base_color; padding: 18px; border: 1px solid alpha(@theme_fg_color,.12); border-radius: 12px; }
.showcase .chart-value { font-weight: 600; }
.showcase .tabs { padding: 0 12px 14px; }
.showcase .status { color: @theme_selected_bg_color; font-weight: bold; }
.showcase button { padding: 8px 14px; }
.showcase button:hover { background: alpha(@theme_selected_bg_color,.16); }
"#);
    gtk4::style_context_add_provider_for_display(
        &gtk4::prelude::WidgetExt::display(&window),
        &css,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    header.add_css_class("mast");
    let title = label("Server-driven UI", "lead");
    title.set_hexpand(true);
    header.append(&title);
    let status = label("Connecting…", "status");
    header.append(&status);
    root.append(&header);
    let stack = Stack::builder().vexpand(true).build();
    let switcher = gtk4::StackSwitcher::builder()
        .stack(&stack)
        .halign(gtk4::Align::Center)
        .build();
    switcher.add_css_class("tabs");
    root.append(&switcher);
    root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    root.append(&stack);

    let live = page(&stack, "feed", "Live screen");
    let links = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    for (index, name) in ["Overview", "Finance", "Study"].iter().enumerate() {
        let btn = button(name);
        let tx = input.clone();
        btn.connect_clicked(move |_| emit(&tx, Event::Section(index as u8)));
        links.append(&btn);
    }
    live.append(&links);
    let feed = Region::new();
    live.append(&feed.root);

    let calc = page(&stack, "loan", "Calculator");
    let loan = Region::new();
    calc.append(&label("Mortgage calculator", "lead"));
    loan.root.add_css_class("sheet");
    calc.append(&loan.root);

    let questions = page(&stack, "quiz", "Quiz");
    let quiz = Region::new();
    let notice = label("", "status");
    quiz.root.add_css_class("sheet");
    questions.append(&quiz.root);
    questions.append(&notice);

    let diagrams = page(&stack, "diagrams", "Diagrams");
    show_diagrams(&diagrams, &leaves)?;
    let preview = page(&stack, "artifact", "Artifact");
    show_preview(&preview);
    let keys = gtk4::EventControllerKey::new();
    let close = input.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        use gtk4::gdk::{Key, ModifierType};
        if key == Key::w && modifiers.contains(ModifierType::CONTROL_MASK) {
            emit(&close, Event::Close);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let tx = input.clone();
    window.connect_close_request(move |_| {
        emit(&tx, Event::Close);
        glib::Propagation::Stop
    });
    Ok((
        window,
        Pages {
            stack,
            feed,
            loan,
            quiz,
            status,
            notice,
            input,
        },
    ))
}
