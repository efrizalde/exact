//! Mid-text editing in a Windows field: caret movement,
//! selection, word operations, click placement, copy/cut, and
//! an IME composition that paints without touching the value
//! until it commits. Inputs are the synthetic ones the window
//! procedure posts for WM_KEYDOWN, WM_CHAR, and WM_IME_*.

use super::*;
use std::sync::Mutex;

fn plan() -> Plan {
    contract::compile(
        "component App\n\
         \x20 state draft = \"hello world\"\n\
         \x20 state caret = -1\n\
         \x20 action editDraft(v: string)\n\
         \x20   draft = v\n\
         \x20 action onCaret(e: InputEvent)\n\
         \x20   caret = e.selectionStart\n\
         \x20 view\n\
         \x20   column\n\
         \x20     textarea value=draft input=editDraft selectionchange=onCaret \
         testId=\"composer\" aria-label=\"Message\" height=60\n\
         \x20     text caret testId=\"caret\"\n",
    )
    .unwrap()
}

struct Rig {
    display: Display,
    field: u32,
    clipboard: Arc<Mutex<Vec<String>>>,
}

impl Rig {
    fn open() -> Self {
        let program = Program::admit_with(plan(), "/", false).expect("field plan admits");
        let clipboard = Arc::new(Mutex::new(Vec::new()));
        let calls = ModuleCalls::none().with_clipboard_sink(clipboard.clone());
        let display = Display::start(
            &program,
            (640, 480),
            96,
            Targets::default(),
            || {},
            Some(calls),
        )
        .unwrap();
        let mut rig = Self {
            field: 0,
            display,
            clipboard,
        };
        rig.send(Input::Expose);
        rig.field = rig.display.host.find("composer").expect("composer field");
        // Click into the field, as a person does.
        let rect = rig.rect();
        rig.send(Input::Down(rect.x + 4, rect.y + 4));
        rig.send(Input::Up(rect.x + 4, rect.y + 4));
        assert_eq!(rig.display.host.focus(), Some(rig.field));
        rig
    }

    fn rect(&self) -> display::Rect {
        self.display
            .host
            .presented()
            .and_then(|painted| {
                painted
                    .controls
                    .iter()
                    .rev()
                    .find(|control| control.node == self.field)
                    .map(|control| control.rect)
            })
            .expect("field is painted as a control")
    }

    fn send(&mut self, input: Input) {
        let mut show = |frame: Frame, _pixels: (u32, u32)| Ok(frame);
        self.display.dispatch(input, &mut show).unwrap();
    }

    fn key(&mut self, name: &'static str) {
        self.send(Input::Stroke(name, Held::default(), false));
    }

    fn shift_key(&mut self, name: &'static str) {
        self.send(Input::Stroke(
            name,
            Held {
                shift: true,
                ..Held::default()
            },
            false,
        ));
    }

    fn control_key(&mut self, name: &'static str) {
        self.send(Input::Stroke(
            name,
            Held {
                control: true,
                ..Held::default()
            },
            false,
        ));
    }

    fn control_shift_key(&mut self, name: &'static str) {
        self.send(Input::Stroke(
            name,
            Held {
                control: true,
                shift: true,
                ..Held::default()
            },
            false,
        ));
    }

    fn text(&self) -> &str {
        self.display.host.field_text(self.field)
    }

    fn selection(&self) -> Option<[u32; 2]> {
        self.display.host.selection(self.field)
    }
}

#[test]
fn caret_moves_and_selection_replaces() {
    let mut rig = Rig::open();
    // Home, then type at the start: mid-text insert.
    rig.key("Home");
    assert_eq!(rig.selection(), Some([0, 0]));
    assert_eq!(rig.display.host.text("caret").as_deref(), Some("0"));
    rig.send(Input::Char('X'));
    assert_eq!(rig.text(), "Xhello world");
    assert_eq!(rig.selection(), Some([1, 1]));

    // Shift+Right five times selects "hello"; typing replaces it.
    for _ in 0..5 {
        rig.shift_key("ArrowRight");
    }
    assert_eq!(rig.selection(), Some([1, 6]));
    rig.send(Input::Char('Y'));
    assert_eq!(rig.text(), "XY world");
    assert_eq!(rig.selection(), Some([2, 2]));

    // A plain Left over a selection collapses to its start.
    rig.shift_key("ArrowRight");
    rig.shift_key("ArrowRight");
    assert_eq!(rig.selection(), Some([2, 4]));
    rig.key("ArrowLeft");
    assert_eq!(rig.selection(), Some([2, 2]));

    // Delete takes the character after the caret; Backspace
    // over a selection takes the selection.
    rig.key("Delete");
    assert_eq!(rig.text(), "XYworld");
    rig.key("End");
    rig.shift_key("ArrowLeft");
    rig.shift_key("ArrowLeft");
    rig.key("Backspace");
    assert_eq!(rig.text(), "XYwor");
    assert_eq!(rig.selection(), Some([5, 5]));
}

#[test]
fn word_movement_and_word_delete() {
    let mut rig = Rig::open();
    rig.key("End");
    rig.control_key("ArrowLeft");
    assert_eq!(
        rig.selection(),
        Some([6, 6]),
        "word back lands on \"world\""
    );
    rig.control_shift_key("ArrowRight");
    assert_eq!(
        rig.selection(),
        Some([6, 11]),
        "word select covers \"world\""
    );
    rig.key("Delete");
    assert_eq!(rig.text(), "hello ");
    // Ctrl+Backspace takes the word before the caret.
    rig.control_key("Backspace");
    assert_eq!(rig.text(), "");
    // Ctrl+Delete takes the word after it.
    rig.send(Input::Paste("foo bar".into()));
    rig.key("Home");
    rig.control_key("Delete");
    assert_eq!(rig.text(), "bar");
}

#[test]
fn click_places_caret_and_drag_selects() {
    let mut rig = Rig::open();
    let rect = rig.rect();
    // Click just after "hello" (the painter's own measure).
    let x = rect.x + 4 + display::font::width("hello") as i32;
    rig.send(Input::Down(x, rect.y + 4));
    rig.send(Input::Up(x, rect.y + 4));
    assert_eq!(rig.selection(), Some([5, 5]));
    rig.send(Input::Char('!'));
    assert_eq!(rig.text(), "hello! world");

    // Drag from after "hello!" to the end selects the rest.
    let rect = rig.rect();
    let from = rect.x + 4 + display::font::width("hello!") as i32;
    let to = rect.x + 4 + display::font::width("hello! world") as i32;
    rig.send(Input::Down(from, rect.y + 4));
    rig.send(Input::Move(to, rect.y + 4));
    rig.send(Input::Up(to, rect.y + 4));
    assert_eq!(rig.selection(), Some([6, 12]));
    rig.key("Backspace");
    assert_eq!(rig.text(), "hello!");
}

#[test]
fn select_all_copy_cut_paste() {
    let mut rig = Rig::open();
    rig.control_key("a");
    assert_eq!(rig.selection(), Some([0, 11]));
    rig.send(Input::Copy);
    assert_eq!(rig.clipboard.lock().unwrap().as_slice(), ["hello world"]);
    assert_eq!(rig.text(), "hello world", "copy leaves the text");
    rig.send(Input::Cut);
    assert_eq!(rig.text(), "");
    assert_eq!(
        rig.clipboard.lock().unwrap().as_slice(),
        ["hello world", "hello world"]
    );
    rig.send(Input::Paste("hello world".into()));
    assert_eq!(rig.text(), "hello world");
    assert_eq!(rig.selection(), Some([11, 11]));
}

#[test]
fn ime_composition_paints_then_commits() {
    let mut rig = Rig::open();
    // Compose mid-text: the value stands until the commit.
    rig.key("Home");
    for _ in 0..5 {
        rig.key("ArrowRight");
    }
    rig.send(Input::Compose("に".into()));
    assert_eq!(rig.text(), "hello world", "composition is not the value");
    assert_eq!(rig.display.host.composition(rig.field), Some("に"));
    rig.send(Input::Compose("にほん".into()));
    assert_eq!(rig.display.host.composition(rig.field), Some("にほん"));
    assert_eq!(rig.text(), "hello world");

    // The commit inserts at the caret and ends the composition.
    rig.send(Input::Commit("日本".into()));
    assert_eq!(rig.text(), "hello日本 world");
    assert_eq!(rig.display.host.composition(rig.field), None);
    assert_eq!(rig.selection(), Some([7, 7]));
    assert_eq!(rig.display.host.text("caret").as_deref(), Some("7"));

    // A cancelled composition inserts nothing.
    rig.send(Input::Compose("かな".into()));
    rig.send(Input::Compose(String::new()));
    assert_eq!(rig.text(), "hello日本 world");
    assert_eq!(rig.display.host.composition(rig.field), None);

    // A commit over a selection replaces it, like typing.
    rig.control_key("a");
    rig.send(Input::Compose("x".into()));
    rig.send(Input::Commit("置換".into()));
    assert_eq!(rig.text(), "置換");
    assert_eq!(rig.selection(), Some([2, 2]));
}
