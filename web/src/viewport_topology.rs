//! Browser media preferences, posture and viewport segments rendered only for selected viewport reads.

use super::{quote, value, viewport_size, Checked, Plan};
use exact_plan_analysis::{
    viewport::{Contrast, Pointer, Viewport},
    viewport_reads::{Constant, Reads},
};

// No match also covers browsers without the media feature.
const CONTRAST_QUERIES: [Contrast; 3] = [Contrast::More, Contrast::Less, Contrast::Custom];

#[derive(Clone, Copy)]
pub(super) enum Field {
    PixelRatio,
    ColorScheme,
    Contrast,
    ReducedMotion,
    ReducedTransparency,
    DisplayMode,
    KeyboardHeight,
    SafeArea(&'static str, &'static str),
    Posture,
    Horizontal,
    Vertical,
}

impl Field {
    const ALL: [Self; 14] = [
        Self::PixelRatio,
        Self::ColorScheme,
        Self::Contrast,
        Self::ReducedMotion,
        Self::ReducedTransparency,
        Self::DisplayMode,
        Self::KeyboardHeight,
        Self::SafeArea("safeAreaTop", "top"),
        Self::SafeArea("safeAreaRight", "right"),
        Self::SafeArea("safeAreaBottom", "bottom"),
        Self::SafeArea("safeAreaLeft", "left"),
        Self::Posture,
        Self::Horizontal,
        Self::Vertical,
    ];

    pub(super) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::PixelRatio => "devicePixelRatio",
            Self::ColorScheme => "prefersColorScheme",
            Self::Contrast => "prefersContrast",
            Self::ReducedMotion => "prefersReducedMotion",
            Self::ReducedTransparency => "prefersReducedTransparency",
            Self::DisplayMode => "displayMode",
            Self::KeyboardHeight => "keyboardHeight",
            Self::SafeArea(name, _) => name,
            Self::Posture => "devicePosture",
            Self::Horizontal => "horizontalViewportSegments",
            Self::Vertical => "verticalViewportSegments",
        }
    }

    fn watcher(self) -> &'static str {
        match self {
            Self::PixelRatio => "platformPixelRatio",
            Self::ColorScheme => "platformColorScheme",
            Self::Contrast => "platformContrast",
            Self::ReducedMotion => "platformReducedMotion",
            Self::ReducedTransparency => "platformReducedTransparency",
            Self::DisplayMode => "platformDisplayMode",
            Self::KeyboardHeight => "platformKeyboardHeight",
            Self::SafeArea(..) => "platformSafeArea",
            Self::Posture => "platformDevicePosture",
            Self::Horizontal => "platformHorizontalViewportSegments",
            Self::Vertical => "platformVerticalViewportSegments",
        }
    }

    pub(super) fn read(self) -> String {
        let watcher = self.watcher();
        match self {
            Self::ReducedTransparency | Self::ReducedMotion => format!("{watcher}.matches"),
            Self::ColorScheme => format!("({watcher}.matches?'dark':'light')"),
            Self::Contrast => format!(
                "({watcher}.find(([,q])=>q.matches)?.[0]??'{}')",
                Contrast::default().keyword()
            ),
            Self::SafeArea(_, edge) => format!("{watcher}.{edge}()"),
            _ => format!("{watcher}.read()"),
        }
    }

    fn window(self) -> bool {
        matches!(self, Self::DisplayMode | Self::KeyboardHeight)
    }

    fn media_query(self) -> Option<&'static str> {
        match self {
            Self::ReducedMotion => Some("(prefers-reduced-motion: reduce)"),
            Self::ReducedTransparency => Some("(prefers-reduced-transparency: reduce)"),
            Self::ColorScheme => Some("(prefers-color-scheme: dark)"),
            _ => None,
        }
    }

    fn axis(self) -> Option<&'static str> {
        match self {
            Self::Horizontal => Some("horizontal"),
            Self::Vertical => Some("vertical"),
            _ => None,
        }
    }

    pub(super) fn valid(self, input: &str) -> String {
        match self {
            Self::PixelRatio => format!("(Number.isFinite({input})&&{input}>0)"),
            Self::ColorScheme => format!("({input}==='light'||{input}==='dark')"),
            Self::Contrast => {
                let choices = CONTRAST_QUERIES.map(Contrast::keyword).join("','");
                format!(
                    "['{}','{choices}'].includes({input})",
                    Contrast::default().keyword()
                )
            }
            Self::ReducedTransparency | Self::ReducedMotion => {
                format!("typeof {input}==='boolean'")
            }
            Self::SafeArea(..) => format!("(Number.isFinite({input})&&{input}>=0)"),
            Self::KeyboardHeight => {
                format!("(Number.isInteger({input})&&{input}>=0)")
            }
            Self::DisplayMode => format!("typeof {input}==='string'"),
            Self::Posture => format!("({input}==='continuous'||{input}==='folded')"),
            Self::Horizontal | Self::Vertical => {
                format!("Number.isInteger({input})&&{input}>=1&&{input}<=4294967295")
            }
        }
    }
}

pub(super) struct Watches<'a> {
    fields: Vec<Field>,
    reads: &'a Reads,
}

impl<'a> Watches<'a> {
    pub(super) fn new(reads: &'a Reads) -> Self {
        Self {
            reads,
            fields: Field::ALL
                .into_iter()
                .filter(|field| reads.reads(field.name()))
                .collect(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    // All edges share a single observer and lifetime.
    fn subscriptions(&self) -> impl Iterator<Item = Field> + '_ {
        let mut seen = std::collections::BTreeSet::new();
        self.fields
            .iter()
            .copied()
            .filter(move |field| seen.insert(field.watcher()))
    }

    pub(super) fn install(&self, script: &mut String, changed: &str) {
        use std::fmt::Write;
        if self.fields.iter().any(|f| f.window()) {
            script.push_str(include_str!("viewport-window.js"));
        }
        if self.fields.iter().any(|f| matches!(f, Field::PixelRatio)) {
            script.push_str(include_str!("viewport-resolution.js"));
        }
        if self.fields.iter().any(|f| matches!(f, Field::Posture)) {
            script.push_str(include_str!("viewport-posture.js"));
        }
        if self.fields.iter().any(|f| f.axis().is_some()) {
            script.push_str(include_str!("viewport-segments.js"));
        }
        for field in self.subscriptions() {
            let watcher = field.watcher();
            if let Some(axis) = field.axis() {
                write!(
                    script,
                    "const {watcher}=watchViewportSegments('{axis}',{changed});"
                )
                .unwrap();
            } else if let Some(query) = field.media_query() {
                write!(script, "const {watcher}=matchMedia('{query}');{watcher}.addEventListener('change',{changed});").unwrap();
            } else if matches!(field, Field::Contrast) {
                let baked = Viewport::default();
                let differs = changes_answer(self.reads, field.name(), baked);
                let queries = CONTRAST_QUERIES
                    .into_iter()
                    .filter(|&contrast| {
                        let mut sample = baked;
                        sample.preferences.contrast = contrast;
                        differs(sample)
                    })
                    .map(|contrast| {
                        let value = contrast.keyword();
                        format!("['{value}',matchMedia('(prefers-contrast: {value})')]")
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                write!(script, "const {watcher}=[{queries}];for(const [,q]of {watcher})q.addEventListener('change',{changed});").unwrap();
            } else if matches!(field, Field::SafeArea(..)) {
                script.push_str(include_str!("viewport-safe-area.js"));
                write!(script, "const {watcher}=watchSafeArea({changed},{{").unwrap();
                for &field in &self.fields {
                    if let Field::SafeArea(_, edge) = field {
                        write!(script, "{edge}:'env(safe-area-inset-{edge},0px)',").unwrap();
                    }
                }
                script.push_str("});");
            } else if field.window() {
                write!(
                    script,
                    "const {watcher}=watchWindowFact('{}',{changed});",
                    field.name()
                )
                .unwrap();
            } else if matches!(field, Field::PixelRatio) {
                write!(
                    script,
                    "const {watcher}=watchViewportResolution({changed});"
                )
                .unwrap();
            } else {
                write!(script, "const {watcher}=watchViewportPosture({changed});").unwrap();
            }
        }
    }

    pub(super) fn close(&self, script: &mut String, changed: &str) {
        use std::fmt::Write;
        for field in self.subscriptions() {
            let watcher = field.watcher();
            if field.media_query().is_some() {
                write!(script, "{watcher}.removeEventListener('change',{changed});").unwrap();
            } else if matches!(field, Field::Contrast) {
                write!(
                    script,
                    "for(const [,q]of {watcher})q.removeEventListener('change',{changed});"
                )
                .unwrap();
            } else {
                write!(script, "{watcher}.close();").unwrap();
            }
        }
    }

    pub(super) fn refresh(&self, script: &mut String) {
        use std::fmt::Write;
        for field in self.subscriptions() {
            if field.media_query().is_none()
                && !matches!(field, Field::Contrast | Field::SafeArea(..))
            {
                write!(script, "{}.refresh();", field.watcher()).unwrap();
            }
        }
    }
}

// A preference that leaves every comparison unchanged can use the baked answer.
fn changes_answer(reads: &Reads, field: &str, baked: Viewport) -> impl Fn(Viewport) -> bool {
    let comparisons = reads.comparisons_for(field);
    move |sample| match &comparisons {
        Some(tests) => tests
            .iter()
            .any(|test| test.holds(&sample) != test.holds(&baked)),
        None => sample != baked,
    }
}

fn pointer_difference(reads: &Reads, baked: Viewport) -> Option<String> {
    if !reads.reads("pointer") {
        return None;
    }
    let differs = changes_answer(reads, "pointer", baked);
    let queries = [Pointer::Fine, Pointer::Coarse, Pointer::None]
        .into_iter()
        .filter(|&pointer| {
            let mut sample = baked;
            sample.preferences.pointer = pointer;
            differs(sample)
        })
        .map(|pointer| format!("(pointer: {})", pointer.keyword()))
        .collect::<Vec<_>>();
    (!queries.is_empty()).then(|| queries.join(","))
}

/// Hide the mount only while the measured answers differ from the snapshot.
pub(crate) fn paint_guard(
    plan: &Plan,
    document: bool,
    painted: Option<&exact_plan_analysis::viewport_reads::Reads>,
) -> Checked<String> {
    if !document {
        return Err(
            "an embedded mount does not measure itself yet; publish a standalone document".into(),
        );
    }
    let all = plan.viewport_reads();
    let reads = painted.unwrap_or(all);
    let topology = Watches::new(reads);
    let baked = Viewport::default();
    let pointer = pointer_difference(reads, baked);
    let mut differences = Vec::new();
    let mut inputs = Vec::new();
    for (field, size) in [("width", baked.width), ("height", baked.height)] {
        if !reads.reads(field) {
            continue;
        }
        let input = format!("v[{}]", inputs.len());
        inputs.push(viewport_size(field).expect("admitted size"));
        if let Some(media) = reads.media_for(field) {
            for m in media {
                differences.push(format!(
                    "({})!=={}",
                    viewport_comparison(m.op, &m.constant, &input)?,
                    m.holds(&baked)
                ));
            }
        } else {
            differences.push(format!("{input}!=={size}"));
        }
    }
    let resize = !inputs.is_empty();
    if !resize && topology.is_empty() && pointer.is_none() {
        return Ok(String::new());
    }
    let mut inputs: Vec<_> = inputs.into_iter().map(str::to_owned).collect();
    let mut valid = if topology.is_empty() {
        "v.every(n=>Number.isInteger(n)&&n>=0)".into()
    } else {
        let sizes = inputs.len();
        format!("v.slice(0,{sizes}).every(n=>Number.isInteger(n)&&n>=0)")
    };
    for &field in &topology.fields {
        use std::fmt::Write;
        let input = format!("v[{}]", inputs.len());
        inputs.push(field.read());
        write!(valid, "&&{}", field.valid(&input)).unwrap();
        if matches!(field, Field::SafeArea(..)) {
            differences.push(format!("{input}!==0"));
        } else if let Some(comparisons) = reads.comparisons_for(field.name()) {
            for comparison in comparisons {
                differences.push(format!(
                    "({})!=={}",
                    viewport_comparison(comparison.op, &comparison.constant, &input)?,
                    comparison.holds(&baked)
                ));
            }
        } else {
            let baked = baked.field(field.name()).expect("admitted viewport fact");
            differences.push(format!("{input}!=={}", value(&baked)?));
        }
    }
    if !topology.is_empty() {
        valid = format!("({valid})");
    }
    let mut install = String::new();
    let mut close = String::new();
    topology.install(&mut install, "check");
    topology.close(&mut close, "check");
    if let Some(query) = pointer {
        use std::fmt::Write;
        write!(
            install,
            "const pointer=matchMedia({});pointer.addEventListener('change',check);",
            quote(&query)
        )
        .unwrap();
        differences.push("pointer.matches".into());
        close.push_str("pointer.removeEventListener('change',check);");
    }
    if resize {
        install.push_str("addEventListener('resize',check);");
        close.push_str("removeEventListener('resize',check);");
    }
    let sample = if inputs.is_empty() {
        String::new()
    } else {
        format!("const v=[{}];if(!{valid})return;", inputs.join(","))
    };
    let condition = differences.join("||");
    let guard = format!(
        "<script>(()=>{{const root=document.currentScript.parentElement,guard=document.createElement('style');guard.dataset.exactViewportPending='';guard.textContent='@media screen{{body,body *{{visibility:hidden!important}}}}';const check=()=>{{{sample}if({condition})document.head.append(guard);else guard.remove();}},reveal=()=>{{guard.remove();clearTimeout(timer);{close}removeEventListener('error',reveal);delete root._viewportReveal;}},timer=setTimeout(reveal,1000);root._viewportReveal=reveal;addEventListener('error',reveal);{install}check();document.currentScript.remove();}})();</script>"
    );
    Ok(guard)
}

pub(super) fn viewport_comparison(
    opcode: exact_plan::Opcode,
    constant: &Constant,
    input: &str,
) -> Checked<String> {
    use exact_plan::Opcode::*;
    let op = match opcode {
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        Eq => "===",
        Ne => "!==",
        _ => {
            return Err(
                "viewport comparison has no web operator; use <, <=, >, >=, == or !=".into(),
            )
        }
    };
    let constant = match constant {
        Constant::Number(v) => v.to_string(),
        Constant::Str(v) => quote(v),
        Constant::Bool(v) => v.to_string(),
    };
    Ok(format!("{input}{op}{constant}"))
}
