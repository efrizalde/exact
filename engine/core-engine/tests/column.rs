//! A core engine's metric column is its own (LLP 1190, the Apple host's third piece;
//! `rules/RULES.md` P12). Two engines alive in one process, each given a column by its
//! host, show a plan in their own while the process's one switch
//! (`exact_kernel_style::style::metrics::set_column`), which the current engine reads, is thrown
//! through every column. Each case is one way a value takes its meaning from a column: a
//! metric the compiler names, on a box, a font and a colour; a base length an author
//! names, on a box and a corner, chosen by state, and through a design's own entry. This
//! target holds this test alone: the switch is the process's, and another test here would
//! see it move.
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use exact_kernel_style::style::metrics::{self, set_column, Column};
use exact_kernel_style::StyleId;
use exact_plan::{asm::Asm, BindingKind, Plan};
use exact_scene::Snapshot;
use std::rc::Rc;

/// A length the compiler supplies by name, which each column gives its own value.
const METRIC: &str = "-exact-grouped-card-inset";

/// One sample under a 200-point column, and what gives it a value that a column decides.
struct Case {
    name: &'static str,
    /// The sample's line, as an author writes it.
    sample: &'static str,
    /// A row the compiler implies on the sample and the metric it names: the sample's
    /// authored opacity becomes that unwritten row.
    implied: Option<(StyleId, &'static str)>,
    /// The design's own entries.
    theme: &'static str,
}

const CASES: &[Case] = &[
    Case {
        name: "a metric on a box",
        sample: "view opacity=0.5 testId=\"sample\"",
        implied: Some((StyleId::MarginLeft, METRIC)),
        theme: "",
    },
    Case {
        name: "a metric that names a font",
        sample: "text \"words\" opacity=0.5 testId=\"sample\"",
        implied: Some((StyleId::FontSize, "-exact-grouped-footer-font")),
        theme: "",
    },
    Case {
        name: "a base length on a box",
        sample: "view margin-left=\"space.xs\" testId=\"sample\"",
        implied: None,
        theme: "",
    },
    Case {
        name: "a base length on a corner",
        sample: "view width=40 height=40 border-radius=\"radius.md\" background-color=\"#0000ff\" testId=\"sample\"",
        implied: None,
        theme: "",
    },
    Case {
        name: "a base length chosen by state",
        sample: "view margin-left=(wide ? \"space.xl\" : \"space.xs\") testId=\"sample\"",
        implied: None,
        theme: "",
    },
];

/// A colour the compiler names. This build publishes no text colour in its scene, so the
/// case is read where a session reads it: its links' answer for the row.
const COLOUR: Case = Case {
    name: "a metric that names a colour",
    sample: "text \"words\" opacity=0.5 testId=\"sample\"",
    implied: Some((StyleId::TextColor, "-exact-grouped-header-color")),
    theme: "",
};

/// Folding this expression would read the process column.
const SCALE_EXPRESSION: Case = Case {
    name: "a theme expression over a base length",
    sample: "view margin-left=\"box.pad\" testId=\"sample\"",
    implied: None,
    theme: "  box.pad: length = calc(space.xs * 2)\n",
};

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let size = r.runs[0].style.font_size;
        Metrics::new(size, size, size * 0.8)
    }
}

fn plan(case: &Case) -> Plan {
    let source = format!(
        "component App\n  state wide = false\n  action widen\n    wide = !wide\n  view\n    column width=200\n      {}\n",
        case.sample
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    if !case.theme.is_empty() {
        let design = format!("forma columns\n\ntheme\n{}", case.theme);
        std::fs::write(dir.path().join("app.forma"), design).unwrap();
    }
    let mut plan = contract::compile_path(&dir.path().join("app.contract"))
        .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
    let Some((row, metric)) = case.implied else {
        return plan;
    };
    let id = exact_plan::StrId(plan.strings.len() as u32);
    plan.strings.push(metric);
    let mut expr = Asm::new();
    expr.str(id);
    let bytes = expr.finish();
    let offset = plan.code.len() as u32;
    plan.code.to_mut().extend_from_slice(&bytes);
    let binding = plan
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::Opacity as u16)
        .unwrap();
    binding.id = row as u16;
    binding.written = false;
    binding.expr = exact_plan::Code {
        offset,
        len: bytes.len() as u32,
    };
    plan
}

/// The metric's value in a column, in points.
fn inset(column: Column) -> f32 {
    match metrics::value(metrics::named(METRIC).unwrap(), column) {
        exact_kernel_style::generated::MetricValue::Number(n) => n as f32,
        other => panic!("{METRIC} is {other:?}, not a length"),
    }
}

fn viewport(font: f32) -> Viewport {
    Viewport {
        width: 320.,
        height: 640.,
        font,
    }
}

/// Another width and another body size each step: a named font is read at the body.
fn width_at(step: usize) -> Viewport {
    Viewport {
        width: 320. + 8. * step as f32,
        ..viewport(16. + step as f32)
    }
}

/// An engine and the scene its host holds.
struct Shown {
    engine: CoreEngine,
    scene: Snapshot,
}
impl Shown {
    fn open(plan: &Rc<Plan>, id: u64, column: Column) -> Self {
        let host = HostInputs {
            viewport: viewport(16.),
            platform: Box::new(Fixed),
            column,
        };
        let mut engine = CoreEngine::new(plan, id, host).unwrap();
        engine.open("/").unwrap();
        Self {
            engine,
            scene: Snapshot::default(),
        }
    }
    /// Present what the engine publishes.
    fn present(&mut self) {
        if let Some(revision) = self.engine.take_revision().unwrap() {
            self.scene.apply(&revision).unwrap();
            let h = revision.header;
            let receipt = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(self.engine.acknowledge(receipt), Verdict::Accepted);
        }
    }
    /// The sample's left edge in its parent.
    fn sample(&mut self) -> f32 {
        self.present();
        let find = Question::Find {
            test_id: "sample".into(),
        };
        let Ok(Answered::Node(Some(node))) = self.engine.sync(find) else {
            panic!("the sample is not shown")
        };
        self.scene.item(node).unwrap().node.x
    }
    /// Everything the host holds but the header, which names the session.
    fn scene(&mut self) -> String {
        self.present();
        let mut scene = self.scene.clone();
        scene.header = Default::default();
        format!("{scene:#?}")
    }
    /// The session once its first scene is presented and its viewport becomes `next`.
    fn at(mut self, next: Viewport) -> Self {
        self.present();
        assert_eq!(self.engine.resize(next), Verdict::Accepted);
        self
    }
    /// What a session in `column` shows in a viewport when the process shows `column`
    /// too: what any session given `column` must show, whatever the process shows.
    fn in_its_own_process(plan: &Rc<Plan>, column: Column, body: Viewport) -> String {
        set_column(column);
        Self::open(plan, 9, column).at(body).scene()
    }
}

/// The links a session in a column reads its styles through: the dynamic loader's with
/// the column an engine states over them, and the dynamic loader's for that column.
const LINKS: [fn(Column) -> exact_core_plan::Links; 2] = [
    |column| exact_core_link::DYNAMIC.in_column(column),
    exact_core_link::dynamic,
];

const PROCESS: [Column; 6] = [
    Column::Mac,
    Column::Ios,
    Column::Web,
    Column::Neutral,
    Column::Material,
    Column::Terminal,
];

#[test]
fn two_engines_alive_at_once_lay_out_at_their_own_columns() {
    the_metric_table_and_a_host_that_reads_the_switch();
    product_metrics_leave_the_hosts_typography_intact();
    let mut failures = Vec::new();
    for case in CASES {
        let plan = Rc::new(plan(case));
        // Each session is built while the process shows the other's column, and the
        // switch moves again before every later step.
        set_column(Column::Mac);
        let mut on_ios = Shown::open(&plan, 1, Column::Ios);
        set_column(Column::Ios);
        let mut on_mac = Shown::open(&plan, 2, Column::Mac);
        let mut apart = false;
        for (step, shown) in PROCESS.into_iter().enumerate() {
            let body = width_at(step);
            let ios = Shown::in_its_own_process(&plan, Column::Ios, body);
            let mac = Shown::in_its_own_process(&plan, Column::Mac, body);
            apart |= ios != mac;
            set_column(shown);
            // Each step lays both sessions out at another width under the column the
            // process now shows, and builds two more under it.
            on_ios.present();
            on_mac.present();
            assert_eq!(on_ios.engine.resize(body), Verdict::Accepted);
            assert_eq!(on_mac.engine.resize(body), Verdict::Accepted);
            let mut built_ios = Shown::open(&plan, 3, Column::Ios).at(body);
            let mut built_mac = Shown::open(&plan, 4, Column::Mac).at(body);
            for (session, held, own) in [
                ("the iOS session", &mut on_ios, &ios),
                ("the Mac session", &mut on_mac, &mac),
                ("an iOS session built", &mut built_ios, &ios),
                ("a Mac session built", &mut built_mac, &mac),
            ] {
                if held.scene() != *own {
                    failures.push(format!("{}: {session} under {shown:?}", case.name));
                }
            }
        }
        if !apart {
            failures.push(format!("{}: tells no two columns apart", case.name));
        }
    }
    let colour = plan(&COLOUR);
    let row = colour
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::TextColor as u16)
        .unwrap();
    // The links of a session in a column: every engine's, and the dynamic loader's.
    let answers =
        |column| LINKS.map(|links| exact_core_plan::linked_literal(&colour, &row, links(column)));
    set_column(Column::Ios);
    let ios = answers(Column::Ios);
    set_column(Column::Mac);
    let mac = answers(Column::Mac);
    assert!(ios[0].is_some() && mac[0].is_some() && ios[0] != mac[0]);
    for shown in PROCESS {
        set_column(shown);
        if (answers(Column::Ios), answers(Column::Mac)) != (ios, mac) {
            failures.push(format!("{}: its links under {shown:?}", COLOUR.name));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    let host = HostInputs {
        viewport: viewport(16.),
        platform: Box::new(Fixed),
        column: Column::Mac,
    };
    let refused = CoreEngine::new(&Rc::new(plan(&SCALE_EXPRESSION)), 5, host).err();
    assert!(
        refused
            .as_ref()
            .is_some_and(|e| e.contains("theme.contextual")),
        "{refused:?}"
    );
}

/// The first case against the metric table itself, and the seed: a session whose host
/// reads the process's switch for its column lays out at whatever the process shows,
/// which the two beside it must not.
fn the_metric_table_and_a_host_that_reads_the_switch() {
    let plan = Rc::new(plan(&CASES[0]));
    let (ios, mac) = (inset(Column::Ios), inset(Column::Mac));
    assert_ne!(ios, mac, "the metric tells the two columns apart");
    let mut on_ios = Shown::open(&plan, 1, Column::Ios);
    set_column(Column::Ios);
    let mut on_mac = Shown::open(&plan, 2, Column::Mac);
    let mut read_by_a_host = Vec::new();
    for (step, shown) in PROCESS.into_iter().enumerate() {
        set_column(shown);
        // Each step restyles both sessions' roots at another body size under the column
        // the process now shows.
        let body = viewport(16. + step as f32);
        assert_eq!(on_ios.engine.resize(body), Verdict::Accepted);
        assert_eq!(on_mac.engine.resize(body), Verdict::Accepted);
        assert_eq!(on_ios.sample(), ios, "the iOS session under {shown:?}");
        assert_eq!(on_mac.sample(), mac, "the Mac session under {shown:?}");
        let mut reading = Shown::open(&plan, 3, metrics::column());
        assert_eq!(
            reading.sample(),
            inset(shown),
            "a host that reads {shown:?}"
        );
        read_by_a_host.push(reading.sample());
    }
    assert!(read_by_a_host.contains(&ios) && read_by_a_host.contains(&mac));
}

// A product can select a common style column while using the platform's named fonts.
fn product_metrics_leave_the_hosts_typography_intact() {
    struct Body;
    impl StyledPlatform for Body {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let style = &r.runs[0].style;
            assert_eq!(style.font_size, 17.);
            assert_eq!(style.line_height, Some(22.));
            Metrics::new(40., 22., 16.)
        }
    }
    let plan = plan(&Case {
        name: "a named iOS font inside a product inset",
        sample: r#"text "Body" font-size="-exact-body" opacity=0.5 testId="sample""#,
        implied: Some((StyleId::MarginLeft, METRIC)),
        theme: "",
    });
    assert_ne!(inset(Column::Ios), inset(Column::Mac));
    for column in [Column::Web, Column::Mac] {
        let host = HostInputs {
            viewport: viewport(17.),
            platform: Box::new(Body),
            column: Column::Ios,
        };
        let mut engine =
            CoreEngine::product(&plan, 1, host, exact_core_link::DYNAMIC.in_column(column))
                .unwrap();
        engine.open("/").unwrap();
        let mut shown = Shown {
            engine,
            scene: Snapshot::default(),
        };
        assert_eq!(shown.sample(), inset(column));
    }
}
