//! Static and live attribute rows share their element scope and value printer.
use crate::expr::{lower, Scope};
use crate::plan::Plan;
use exact_kernel_style::{PropId, PropValue};

#[path = "destructive.rs"]
pub(crate) mod destructive;
#[path = "idref.rs"]
pub(crate) mod idref;
use idref::{instance_id, repeated_site};
pub(crate) use idref::{site_scope, site_scope_cached, target_site, MountedIds};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Printer {
    String,
    Number,
    Boolean,
    Presence,
    InversePresence,
    Tokens,
    Reference,
    References,
    Image,
    Media,
    Href,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Any,
    Input,
    FormControl,
    Disableable,
    Field,
    Value,
    Button,
    HtmlButton,
    Dialog,
    Html(&'static str),
    Image,
    Media,
    Video,
    Link,
    Svg(&'static str),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    Attribute(&'static str, Printer, Target),
    List(&'static str, Printer),
    AtSite(&'static str, SiteValue),
    Text,
    Element,
    Route,
    Metadata(&'static str),
    Elsewhere(&'static str),
    Inert(&'static str),
    Behaviour(&'static str),
    NotYet(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SiteValue {
    GroupedSeparator,
}

impl SiteValue {
    fn present(
        self,
        plan: &Plan,
        site: usize,
        value: Option<bool>,
    ) -> Result<Option<String>, String> {
        match (self, value) {
            (Self::GroupedSeparator, Some(true)) => Ok(Some(crate::grouped::row(plan, site))),
            (Self::GroupedSeparator, Some(false)) => Ok(None),
            (Self::GroupedSeparator, None) => {
                Err("the grouped separator needs a literal Boolean".into())
            }
        }
    }
}

#[rustfmt::skip]
pub(crate) const fn disposition(id: PropId) -> Disposition {
    use Disposition::*;
    use PropId as P;
    match id {
        P::Id => Attribute("id", Printer::String, Target::Any),
        P::TestId => Attribute("data-testid", Printer::String, Target::Any),
        P::Title => Attribute("title", Printer::String, Target::Any),
        P::Lang => Attribute("lang", Printer::String, Target::Any),
        P::AccessibilityRole => Attribute("role", Printer::String, Target::Any),
        P::AccessibilityLabel => Attribute("aria-label", Printer::String, Target::Any),
        P::AccessibilityHint => Attribute("aria-description", Printer::String, Target::Any),
        P::AccessibilityValueText => Attribute("aria-valuetext", Printer::String, Target::Any),
        P::AccessibilityLive => Attribute("aria-live", Printer::String, Target::Any),
        P::AccessibilityPressed => Attribute("aria-pressed", Printer::String, Target::Any),
        P::AccessibilityHasPopup => Attribute("aria-haspopup", Printer::String, Target::Any),
        P::AccessibilityCurrent => Attribute("aria-current", Printer::String, Target::Any),
        P::AccessibilityInvalid => Attribute("aria-invalid", Printer::String, Target::Any),
        P::AccessibilityOrientation => Attribute("aria-orientation", Printer::String, Target::Any),
        P::AccessibilitySort => Attribute("aria-sort", Printer::String, Target::Any),
        P::AccessibilityValueNow => Attribute("aria-valuenow", Printer::String, Target::Any),
        P::AccessibilityValueMin => Attribute("aria-valuemin", Printer::String, Target::Any),
        P::AccessibilityValueMax => Attribute("aria-valuemax", Printer::String, Target::Any),
        P::AccessibilityKeyShortcuts => Attribute("aria-keyshortcuts", Printer::Tokens, Target::Any),
        P::Popover => Attribute("popover", Printer::String, Target::Any),
        P::AccessibilityChecked => Attribute("aria-checked", Printer::Boolean, Target::Any),
        P::AccessibilitySelected => Attribute("aria-selected", Printer::Boolean, Target::Any),
        P::AccessibilityExpanded => Attribute("aria-expanded", Printer::Boolean, Target::Any),
        P::AccessibilityDisabled => Attribute("aria-disabled", Printer::Boolean, Target::Any),
        P::AccessibilityBusy => Attribute("aria-busy", Printer::Boolean, Target::Any),
        P::AccessibilityElementsHidden => Attribute("aria-hidden", Printer::Boolean, Target::Any),
        P::AccessibilityModal => Attribute("aria-modal", Printer::Boolean, Target::Any),
        P::AccessibilityRequired => Attribute("aria-required", Printer::Boolean, Target::Any),
        P::AccessibilityAtomic => Attribute("aria-atomic", Printer::Boolean, Target::Any),
        P::AccessibilityControls => Attribute("aria-controls", Printer::References, Target::Any),
        P::AccessibilityDescribedBy => Attribute("aria-describedby", Printer::References, Target::Any),
        P::AccessibilityLabelledBy => Attribute("aria-labelledby", Printer::References, Target::Any),
        P::AccessibilityActiveDescendant => Attribute("aria-activedescendant", Printer::Reference, Target::Any),
        P::Popovertarget => Attribute("popovertarget", Printer::Reference, Target::Button),
        P::Commandfor => Attribute("commandfor", Printer::Reference, Target::Button),
        P::Popovertargetaction => Attribute("popovertargetaction", Printer::String, Target::Button),
        P::Command => Attribute("command", Printer::String, Target::Button),
        P::Closedby => Attribute("closedby", Printer::String, Target::Dialog),
        P::Inert => Attribute("inert", Printer::Presence, Target::Any),
        P::Autofocus => Attribute("autofocus", Printer::Presence, Target::Any),
        P::Disabled => Attribute("disabled", Printer::Presence, Target::Disableable),
        P::Checked => Attribute("checked", Printer::Presence, Target::Input),
        P::Multiple => Attribute("multiple", Printer::Presence, Target::Input),
        P::TabIndex => Attribute("tabindex", Printer::Number, Target::Any),
        P::AccessibilityHeadingLevel => Attribute("aria-level", Printer::Number, Target::Any),
        P::AccessibilityPosInSet => Attribute("aria-posinset", Printer::Number, Target::Any),
        P::AccessibilitySetSize => Attribute("aria-setsize", Printer::Number, Target::Any),
        P::ImageSource => Attribute("src", Printer::Image, Target::Image),
        P::Decoding => Attribute("decoding", Printer::String, Target::Image),
        P::DefaultSurface => Inert("the browser paints its default popover surface"),
        P::SafeAreaExtend => Inert("the browser paints the image within its authored box"),
        P::Loading => Attribute("loading", Printer::String, Target::Image),
        P::Fetchpriority => Attribute("fetchpriority", Printer::String, Target::Image),
        P::Placeholder => Attribute("placeholder", Printer::String, Target::Input),
        P::Value => Attribute("value", Printer::String, Target::Value),
        P::Type => Attribute("type", Printer::String, Target::FormControl),
        P::InputMode => Attribute("inputmode", Printer::String, Target::Input),
        P::Autocapitalize => Attribute("autocapitalize", Printer::String, Target::Input),
        P::Autocorrect => Attribute("autocorrect", Printer::String, Target::Input),
        P::Spellcheck => Attribute("spellcheck", Printer::String, Target::Input),
        P::DropAccept | P::DropReject => NotYet("local drops require browser drag delivery"),
        P::LiftInset | P::LiftRadius | P::LiftBackground =>
            NotYet("link lifts require browser drag delivery"),
        P::Draggable | P::TransferText | P::TransferHtml | P::TransferType | P::TransferData
        | P::TransferPictures | P::TransferFiles | P::TransferNames =>
            NotYet("link transfers require browser drag delivery"),
        P::Springload =>
            Inert("the browser owns drag navigation for ordinary links"),
        P::SearchResultsPlacement =>
            Inert("the browser lays out the results in the authored tree and exposes aria-controls"),
        P::SmartQuotes | P::SmartDashes | P::TextReplacement =>
            Inert("the browser controls text substitutions in its editor"),
        P::Accept => Attribute("accept", Printer::String, Target::Input),
        P::Min => Attribute("min", Printer::String, Target::Input),
        P::Max => Attribute("max", Printer::String, Target::Value),
        P::Step => Attribute("step", Printer::String, Target::Input),
        P::EnterKeyHint => Attribute("enterkeyhint", Printer::String, Target::Input),
        P::Autocomplete => Attribute("autocomplete", Printer::String, Target::Field),
        P::Name => Attribute("name", Printer::String, Target::FormControl),
        P::Rows => Attribute("rows", Printer::Number, Target::Input),
        P::Maxlength => Attribute("maxlength", Printer::Number, Target::Input),
        P::Target => Attribute("target", Printer::String, Target::Link),
        P::Rel => Attribute("rel", Printer::String, Target::Link),
        P::Href => Attribute("href", Printer::Href, Target::Link),
        P::ViewBox => Attribute("viewBox", Printer::String, Target::Svg("svg symbol marker pattern")),
        P::PreserveAspectRatio => Attribute("preserveAspectRatio", Printer::String, Target::Svg("svg symbol image marker pattern")),
        P::Points => Attribute("points", Printer::String, Target::Svg("polyline polygon")),
        P::D => Attribute("d", Printer::String, Target::Svg("path")),
        P::X1 => Attribute("x1", Printer::String, Target::Svg("line linearGradient")),
        P::X2 => Attribute("x2", Printer::String, Target::Svg("line linearGradient")),
        P::Y1 => Attribute("y1", Printer::String, Target::Svg("line linearGradient")),
        P::Y2 => Attribute("y2", Printer::String, Target::Svg("line linearGradient")),
        P::Fx => Attribute("fx", Printer::String, Target::Svg("radialGradient")),
        P::Fy => Attribute("fy", Printer::String, Target::Svg("radialGradient")),
        P::Fr => Attribute("fr", Printer::String, Target::Svg("radialGradient")),
        P::GradientUnits => Attribute("gradientUnits", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::GradientTransform => Attribute("gradientTransform", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::SpreadMethod => Attribute("spreadMethod", Printer::String, Target::Svg("linearGradient radialGradient")),
        P::Offset => Attribute("offset", Printer::String, Target::Svg("stop")),
        P::ClipPathUnits => Attribute("clipPathUnits", Printer::String, Target::Svg("clipPath")),
        P::TextX => Attribute("x", Printer::String, Target::Svg("text tspan")),
        P::TextY => Attribute("y", Printer::String, Target::Svg("text tspan")),
        P::TextDx => Attribute("dx", Printer::String, Target::Svg("text tspan")),
        P::TextDy => Attribute("dy", Printer::String, Target::Svg("text tspan")),
        P::MarkerWidth => Attribute("markerWidth", Printer::String, Target::Svg("marker")),
        P::MarkerHeight => Attribute("markerHeight", Printer::String, Target::Svg("marker")),
        P::RefX => Attribute("refX", Printer::String, Target::Svg("marker")),
        P::RefY => Attribute("refY", Printer::String, Target::Svg("marker")),
        P::Orient => Attribute("orient", Printer::String, Target::Svg("marker")),
        P::MarkerUnits => Attribute("markerUnits", Printer::String, Target::Svg("marker")),
        P::MaskUnits => Attribute("maskUnits", Printer::String, Target::Svg("mask")),
        P::MaskContentUnits => Attribute("maskContentUnits", Printer::String, Target::Svg("mask")),
        P::PatternUnits => Attribute("patternUnits", Printer::String, Target::Svg("pattern")),
        P::PatternContentUnits => Attribute("patternContentUnits", Printer::String, Target::Svg("pattern")),
        P::PatternTransform => Attribute("patternTransform", Printer::String, Target::Svg("pattern")),
        P::FilterUnits => Attribute("filterUnits", Printer::String, Target::Svg("filter")),
        P::PrimitiveUnits => Attribute("primitiveUnits", Printer::String, Target::Svg("filter")),
        P::PathLength => Attribute("pathLength", Printer::Number, Target::Svg("path circle ellipse rect line polyline polygon")),
        P::Text => Text,
        P::Markup => Elsewhere("constant reader pieces lower into ordinary child elements"),
        P::SemanticTag => Element,
        P::NavigationKey => Route,
        P::NavigationBack => Inert("browser history owns Back; the native bar hint emits no element"),
        P::FocusGuide => Inert("browser focus and activation own the web path; the native focus guide emits no element"),
        P::FontShorthand => Elsewhere("the compiler expands font shorthand into its style rows"),
        P::HeadCanonical | P::HeadDescription | P::HeadEdited | P::HeadImage | P::HeadRobots |
        P::HeadStatus | P::HeadTitle => Metadata("document metadata needs its supported head field projection"),
        P::ViewportFit | P::InteractiveWidget => Elsewhere("the standalone document owns viewport metadata"),
        P::AlertPart => Elsewhere("alert parts supply the dialog label and description"),
        P::TabBarMinimize => Inert("the browser draws the authored tabs without a native tab bar"),
        P::NavigationBar => Inert("the browser presents the author's header, not a platform navigation bar"),
        P::NavigationScroll => Inert("the browser scrolls the author's document; no platform bar follows this scroller"),
        P::DisabledStyled => Inert("authored CSS owns disabled paint; the web adds no native dimming overlay"),
        P::Hatch => Inert("a hatch for other hosts keeps the authored element"),
        P::Scope => Attribute("scope", Printer::String, Target::Html("th")),
        P::Editable => Attribute("readonly", Printer::InversePresence, Target::Input),
        P::Datetime => Attribute("data-exact-epoch", Printer::Number, Target::Html("time")),
        P::TimeFormat => Attribute("data-exact-time", Printer::String, Target::Html("time")),
        P::Dataset => Elsewhere("declared data words project to individual HTML attributes"),
        P::ColSpan | P::NativeId | P::RowSpan | P::Sandbox => {
            NotYet("this element or compound value needs its browser cases")
        }
        P::Src => Attribute("src", Printer::Media, Target::Media),
        P::Poster => Attribute("poster", Printer::Image, Target::Video),
        P::Autoplay => Attribute("autoplay", Printer::Presence, Target::Media),
        P::Controls => Attribute("controls", Printer::Presence, Target::Media),
        P::Loop => Attribute("loop", Printer::Presence, Target::Media),
        P::Muted => Attribute("muted", Printer::Presence, Target::Media),
        P::Playsinline => Attribute("playsinline", Printer::Presence, Target::Video),
        P::Disablepictureinpicture => Attribute("disablepictureinpicture", Printer::Presence, Target::Media),
        P::Disableremoteplayback => Attribute("disableremoteplayback", Printer::Presence, Target::Media),
        P::Preload => Attribute("preload", Printer::String, Target::Media),
        P::Crossorigin => Attribute("crossorigin", Printer::String, Target::Media),
        P::Controlslist => Attribute("controlslist", Printer::String, Target::Media),
        P::Volume | P::PlaybackRate | P::CurrentTime | P::Paused | P::PreservesPitch
        | P::PlaybackVisibilityThreshold => {
            Elsewhere("the media controller synchronizes live playback properties")
        }
        P::AllowsPictureInPicturePlayback | P::CanStartPictureInPictureAutomaticallyFromInline
        | P::EntersFullScreenWhenPlaybackBegins | P::ExitsFullScreenWhenPlaybackEnds
        | P::ShowsTimecodes | P::AllowsVideoFrameAnalysis | P::RequiresLinearPlayback
        | P::PreferredPeakBitRate | P::PreferredForwardBufferDuration
        | P::AutomaticallyWaitsToMinimizeStalling | P::PreventsDisplaySleepDuringVideoPlayback => {
            Inert("platform video player hints have no HTML attribute equivalent on the web")
        }
        P::Virtualized => List("data-exact-list", Printer::Boolean),
        P::EstimatedItemHeight => List("data-exact-estimate", Printer::Number),
        P::KeepMounted => Elsewhere("windowed rows retain requested keys"),
        P::IntersectMargin => Attribute("data-exact-intersect-margin", Printer::String, Target::Any),
        P::ReachMargin => List("data-exact-margin", Printer::String),
        P::ButtonStyle => Inert("native button appearance is supplied by authored CSS on the web"),
        P::Destructive => Attribute("data-destructive", Printer::Boolean, Target::HtmlButton),
        P::GroupedRowSeparator => AtSite(crate::grouped::ROW, SiteValue::GroupedSeparator),
        P::ListStyle => Attribute(crate::grouped::LIST, Printer::String, Target::Any),
        P::GroupedAction => Inert("the compiler's sheet places and colours the action as a button row"),
        P::ContextPopover => Attribute("data-exact-context", Printer::String, Target::Any),
        P::ContextPreview => Behaviour("contextPreview needs a context-menu preview controller; use authored dialog content"),
        P::ContextTarget => Behaviour("contextTarget needs a context-menu presenter; use a button and showModal"),
        P::ContextMagnify => Behaviour("contextMagnify needs native preview gesture ownership; use authored dialog content"),
        P::ToolbarPlacement => Behaviour("toolbarPlacement needs toolbar layout and overflow; use an authored header"),
        P::BackgroundMaterial => Behaviour("backgroundMaterial needs material and backdrop compositing; use an authored background-color"),
        P::SwipeContent => Behaviour("swipeContent needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::SwipeLeading => Behaviour("swipeLeading needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::SwipeTrailing => Behaviour("swipeTrailing needs a swipe-action presenter and gesture ownership; use explicit buttons"),
        P::MenuRemove => Behaviour("menuRemove needs a menu controller; use authored dialog buttons"),
        P::MenuKeys => Behaviour("menuKeys needs a menu keyboard controller; use authored dialog buttons"),
        P::MenuOrder => Inert("the browser keeps authored menu rows in document order"),
        P::MenuPlacement => Inert("desktop menu placement retains the ordinary button on the web"),
        P::RetainFocus => Attribute("data-exact-retain-focus", Printer::Presence, Target::HtmlButton),
        P::HeightDragFor => Inert("the validated target site supplies the drag attachment"),
        P::TransformDragFor => Attribute("data-transformdragfor", Printer::Reference, Target::Any),
        P::ReorderFor => Attribute("data-reorderfor", Printer::String, Target::Any),
        P::ReorderGroup => Attribute("data-reordergroup", Printer::String, Target::Any),
        P::NavigationDetent => Attribute("navigationdetent", Printer::String, Target::Any),
        P::NavigationPresentation => Attribute("navigationpresentation", Printer::String, Target::Any),
        P::LayoutMargins | P::DirectionalLayoutMargins | P::PreservesSuperviewLayoutMargins |
        P::InsetsLayoutMarginsFromSafeArea | P::RespectsSystemMinimumLayoutMargins => Inert("native view margins have no browser counterpart"),
        P::ScrollInsetAdjustment | P::ScrollIndicatorAdjustment | P::ScrollContentInset |
        P::ScrollVerticalIndicatorInsets | P::ScrollHorizontalIndicatorInsets =>
            Inert("the browser owns native scroll and indicator adjustment"),
        P::KeyboardDismissMode => Inert("the browser controls software keyboard dismissal during scroll"),
        P::ShowsScrollIndicator | P::Selectable | P::Focusable | P::ScrollLocked | P::NativeViewModuleName |
        P::NativeViewProps | P::ScrollTop | P::ScrollFollowEnd | P::SwipeIndicator |
        P::ScrollLeft | P::EmojiPicker | P::NavigationSource | P::ListItemKey |
        P::EstimatedItemWidth | P::InitialItemCount |
        P::NavigationSplit | P::ScrollRestoration | P::ScrollStart | P::Action | P::ScrollDocument |
        P::Refreshing | P::BitmapWidth | P::BitmapHeight | P::Fe | P::In | P::In2 | P::Result |
        P::StdDeviation | P::FeDx | P::FeDy | P::Operator | P::K1 | P::K2 | P::K3 | P::K4 |
        P::Mode | P::Values | P::EdgeMode | P::FeRadius | P::TableValues |
        P::Slope | P::Intercept | P::Amplitude | P::Exponent | P::BaseFrequency |
        P::NumOctaves | P::Seed | P::StitchTiles | P::FeScale | P::XChannelSelector |
        P::YChannelSelector | P::FeOrder | P::KernelMatrix | P::Divisor | P::Bias |
        P::TargetX | P::TargetY | P::PreserveAlpha | P::SurfaceScale | P::DiffuseConstant |
        P::SpecularConstant | P::SpecularExponent | P::Azimuth | P::Elevation | P::LightX |
        P::LightY | P::LightZ | P::PointsAtX | P::PointsAtY | P::PointsAtZ |
        P::LimitingConeAngle | P::GlassGroup | P::SymbolEffectValue | P::SharedElement |
        P::MediaTitle | P::MediaArtist | P::MediaAlbum | P::MediaArtwork | P::SeekbackwardOffset |
        P::SeekforwardOffset | P::ColorSpace | P::ColorType | P::StatusBarStyle | P::StatusBarAnimation |
        P::ListRows | P::NavigationGrabber | P::Wakelock | P::MidiInputs | P::NavigationInitialDetent |
        P::Start | P::End | P::TextReservation |
        P::Decorations | P::DecorationStyles | P::Partition | P::AppleAllowsBackForwardNavigationGestures | P::AppleAllowsMagnification | P::AppleInactiveSchedulingPolicy | P::Atoms |
        P::AtomStyles | P::AtomFaces | P::Orientationlock |
        P::ParagraphDirs | P::NavigationHistory | P::ReturnPresses | P::SystemBarsHidden |
        P::SvgRelativeFontWeight | P::GlassInteractive | P::Tip | P::TipMessage |
        P::TipImage | P::TipDone => Behaviour("this property needs host behaviour beyond an HTML attribute"),
    }
}

pub(crate) fn is_presence(id: PropId) -> bool {
    matches!(
        disposition(id),
        Disposition::Attribute(_, Printer::Presence | Printer::InversePresence, _)
    )
}

pub(crate) fn editor_scope(control: bool, editable: bool) -> Result<(), String> {
    if control && editable {
        Err("readonly needs a text input or textarea; use disabled on this control".into())
    } else {
        Ok(())
    }
}
pub(crate) fn inert_binding(binding: &exact_plan::BindingsRow) -> bool {
    hatch(binding)
        || (binding.kind == exact_plan::BindingKind::Prop
            && (binding.id == PropId::FocusGuide as u16
                || binding.id == PropId::KeyboardDismissMode as u16
                || exact_kernel_style::safe_area::SCROLL_PROPERTIES
                    .iter()
                    .chain(&exact_kernel_style::safe_area::MARGIN_PROPERTIES)
                    .any(|&prop| binding.id == prop as u16)))
}

pub(crate) fn hatch(binding: &exact_plan::BindingsRow) -> bool {
    binding.kind == exact_plan::BindingKind::Prop && binding.id == PropId::Hatch as u16
}

pub(crate) fn hatch_word(plan: &exact_plan::Plan, code: exact_plan::Code) -> Option<&str> {
    use exact_plan::{Opcode, StrId};
    let mut ops = exact_plan::bytecode::instructions(plan.code(code));
    let word = ops.next()?.ok()?;
    let end = ops.next()?.ok()?;
    (word.op == Opcode::Str && end.op == Opcode::Return && ops.next().is_none())
        .then(|| plan.str(StrId(word.args[0] as u32)))
}

pub(crate) use crate::events::dataset;

pub(crate) const ACTIVE_SITE_WORD: &str = "x";

const DATA_MARKERS: &[&str] = &[
    "control-blank",
    "control-press",
    "exact-app",
    "exact-gesture",
    "exact-preview",
    "preview-origins",
    "exact-inst",
    "exact-world",
    "gesture-slot",
    "head",
    "k",
    "route-col",
    "route-frame",
    "route-list",
    "route-min",
    "route-modal",
    "route-navigate",
    "route-pane",
    "route-split-empty",
    "route-split-fold-hide",
    "route-split-host",
    "route-split-rail",
    "route-split-sep",
    "route-top",
    "route-traverse",
    "route-width",
    "route-window",
    "selection",
    "submit",
    "tooltip-shortcut",
    "window-item",
    "world-cursor",
    "world-options",
    "world-pressed",
    ACTIVE_SITE_WORD,
];

fn reserved_data(word: &str, markers: &[&str]) -> bool {
    contract_lower::dataset::reserved(word)
        || markers.contains(&word)
        || word.strip_prefix("head-").is_some_and(|field| {
            PropId::ALL
                .into_iter()
                .any(|id| crate::head::field(id) == Some(field))
        })
}

#[test]
fn publisher_data_names_are_reserved() {
    use std::{collections::BTreeSet, fs, path::Path};

    fn names(dir: &Path, words: &mut BTreeSet<String>) {
        for file in fs::read_dir(dir).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                names(&path, words);
                continue;
            }
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("rs" | "js" | "css")
            ) || path
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .ends_with("_tests")
            {
                continue;
            }
            let source = fs::read_to_string(path).unwrap();
            data_words(&source, words);
        }
    }

    fn data_words(source: &str, words: &mut BTreeSet<String>) {
        for (offset, _) in source.match_indices("data-") {
            if offset > 0
                && (source.as_bytes()[offset - 1].is_ascii_alphanumeric()
                    || b"_-".contains(&source.as_bytes()[offset - 1]))
            {
                continue;
            }
            let suffix = &source[offset + 5..];
            let word = suffix
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .next()
                .unwrap();
            if contract_lower::dataset::is_word(word) {
                words.insert(word.into());
            } else if word.starts_with("exact-") && word.ends_with('-') {
                // The host reserves this entire namespace, including numbered markers.
                words.insert(format!("{word}1"));
            } else if word.ends_with('-') {
                assert_eq!(
                    word, "head-",
                    "enumerate the names generated by data-{word}"
                );
                words.extend(
                    PropId::ALL
                        .into_iter()
                        .filter_map(crate::head::field)
                        .map(|field| format!("head-{field}")),
                );
            }
        }
        for suffix in source.split(".dataset.").skip(1) {
            let key = suffix
                .split(|c: char| !c.is_ascii_alphanumeric())
                .next()
                .unwrap();
            let mut word = String::new();
            for c in key.chars() {
                if c.is_ascii_uppercase() {
                    word.push('-');
                }
                word.push(c.to_ascii_lowercase());
            }
            if contract_lower::dataset::is_word(&word) {
                words.insert(word);
            }
        }
    }

    let mut words = BTreeSet::new();
    names(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut words,
    );
    let (_fixture, mut request) = crate::regressions_tests::fixture(
        "component App\n  state count = 0\n  action increment\n    count = count + 1\n  view\n    button press=increment\n      text \u{60}${count}\u{60}\n",
    );
    request.development = false;
    let result = crate::build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let mut emitted = BTreeSet::new();
    data_words(&html, &mut emitted);
    assert!(emitted.contains(ACTIVE_SITE_WORD), "{html}");
    words.remove("ui-focus-cycle"); // Like the Markdown options below, this belongs to the author.
    for option in crate::live_replies::AUTHOR_OPTIONS {
        words.remove(&format!("markdown-{option}"));
    }
    words.extend(emitted);
    assert!(words.len() >= 30, "publisher markers collected: {words:?}");

    let unreserved = |markers: &[&str]| {
        words
            .iter()
            .filter(|word| !reserved_data(word, markers))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(
        unreserved(DATA_MARKERS).is_empty(),
        "unreserved publisher markers: {:?}",
        unreserved(DATA_MARKERS),
    );
    let seeded = DATA_MARKERS
        .iter()
        .copied()
        .filter(|&word| word != ACTIVE_SITE_WORD)
        .collect::<Vec<_>>();
    assert_eq!(unreserved(&seeded), [ACTIVE_SITE_WORD]);
}

#[path = "paint_parts.rs"]
mod paint_parts;
pub(crate) use paint_parts::{part_rule, surface_paint};

pub(crate) fn data_name(word: &str) -> Result<String, String> {
    let name = format!("data-{word}");
    if !contract_lower::dataset::is_word(word) {
        return Err(format!("{name} needs lowercase words separated by hyphens"));
    }
    if reserved_data(word, DATA_MARKERS)
        && contract_lower::part_colors::property(word).is_none()
        && !contract_lower::dataset::PAINT_PARTS
            .iter()
            .any(|&(_, key, _)| word == key)
    {
        return Err(format!(
            "{name} is reserved by the web host; choose another data word"
        ));
    }
    Ok(name)
}

pub(crate) fn omitted(id: PropId, value: &str) -> bool {
    match disposition(id) {
        Disposition::Attribute(_, Printer::Presence, _) | Disposition::AtSite(..) => {
            value == "false"
        }
        Disposition::Attribute(_, Printer::InversePresence, _) => value == "true",
        _ => false,
    }
}
// Compare with the last request, since user scrolling changes the DOM value.
pub(crate) const SCROLL_OFFSETS: &str = r#"
function scrollOffsets(node,attrs){
  for(const axis of ['scrollLeft','scrollTop']){
    const value=attrs[axis];
    if(value===undefined||node._offsets?.[axis]===value)continue;
    (node._offsets??={})[axis]=value;
    if(node.isConnected){
      if(node[axis]!==value)node[axis]=value;
    }else queueMicrotask(()=>{if(node.isConnected&&node._offsets[axis]===value)node[axis]=value;});
  }
}
"#;

pub(crate) fn offsets(plan: &Plan) -> bool {
    plan.view_bindings().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && matches!(
                PropId::from_wire(b.id),
                Some(PropId::ScrollTop | PropId::ScrollLeft)
            )
    })
}

pub(crate) fn live(plan: &Plan) -> bool {
    offsets(plan)
        || plan.view_bindings().any(|b| {
            (b.kind == exact_plan::BindingKind::Prop
                && matches!(
                    PropId::from_wire(b.id),
                    Some(PropId::Editable | PropId::RetainFocus)
                )
                && crate::active::reads_state(plan, b.expr))
                || (dataset(&b) && crate::active::depends(plan, b.expr))
        })
}

pub(crate) fn accepts(target: Target, tag: &str, namespace: &str) -> bool {
    match target {
        Target::Any => true,
        Target::Input => matches!(tag, "input" | "textarea"),
        Target::FormControl => matches!(tag, "input" | "textarea" | "button" | "select"),
        Target::Disableable => matches!(tag, "input" | "textarea" | "button" | "select" | "option"),
        Target::Field => matches!(tag, "input" | "textarea" | "select"),
        Target::Value => matches!(tag, "input" | "textarea" | "select" | "option" | "progress"),
        Target::Button => matches!(tag, "button" | "input"),
        Target::HtmlButton => tag == "button" && namespace == super::nodes::HTML,
        Target::Dialog => tag == "dialog",
        Target::Html(name) => tag == name && namespace == super::nodes::HTML,
        Target::Image => tag == "img",
        Target::Media => matches!(tag, "video" | "audio") && namespace == super::nodes::HTML,
        Target::Video => tag == "video" && namespace == super::nodes::HTML,
        Target::Link => matches!(tag, "a" | "use" | "image"),
        Target::Svg(tags) => {
            namespace == super::nodes::SVG && tags.split_ascii_whitespace().any(|t| t == tag)
        }
    }
}

fn row(id: PropId, tag: &str, namespace: &str) -> Result<(&'static str, Printer), String> {
    if namespace == super::nodes::HTML && matches!(tag, "iframe" | "exact-preview") {
        match id {
            PropId::Src => return Ok(("src", Printer::String)),
            PropId::Sandbox => return Ok(("sandbox", Printer::String)),
            _ => {}
        }
    }
    match disposition(id) {
        Disposition::List(name, printer)
            if matches!(tag, "div" | "ul" | "ol") && namespace == super::nodes::HTML =>
        {
            Ok((name, printer))
        }
        Disposition::Attribute(name, printer, target) if accepts(target, tag, namespace) => {
            Ok((name, printer))
        }
        Disposition::Attribute(..) => Err(format!(
            "property {} is not supported on {tag}; use its declared element",
            id.name()
        )),
        Disposition::Behaviour(why) | Disposition::NotYet(why) | Disposition::Metadata(why) => {
            Err(format!("property {} projection: {why}", id.name()))
        }
        _ => Err(format!(
            "property {} needs its structural projection",
            id.name()
        )),
    }
}

#[cfg(test)]
pub(crate) fn attribute(
    id: PropId,
    value: &PropValue,
    tag: &str,
    namespace: &str,
    ids: &[String],
) -> Result<String, String> {
    attribute_with_plan(None, id, value, tag, namespace, ids)
}

fn attribute_with_plan(
    plan: Option<&Plan>,
    id: PropId,
    value: &PropValue,
    tag: &str,
    namespace: &str,
    ids: &[String],
) -> Result<String, String> {
    if matches!(id, PropId::ScrollTop | PropId::ScrollLeft) && plan.is_some() {
        return Ok(String::new());
    }
    if id == PropId::Dataset {
        let data: std::collections::BTreeMap<String, String> = serde_json::from_str(
            value
                .as_str()
                .ok_or("dataset needs a record of text values")?,
        )
        .map_err(|_| "dataset needs a record of text values")?;
        let mut out = String::new();
        for (word, value) in data {
            if contract_lower::part_colors::property(&word).is_some() {
                continue;
            }
            let name = if word == "exact-gesture" {
                "data-exact-gesture".into()
            } else {
                data_name(&word)?
            };
            if let Some(plan) = plan {
                part_rule(plan, &name, &value)?;
            }
            if value.contains('\0') {
                return Err(format!("{name} needs text without NUL"));
            }
            let escaped = super::escape(&value).replace('\r', "&#13;");
            out.push_str(&format!(" {name}=\"{escaped}\""));
        }
        return Ok(out);
    }
    if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) || id == PropId::ScrollDocument && value.as_bool() == Some(false)
        || id == PropId::BackgroundMaterial
            && matches!(value.as_str(), Some("glass" | "sidebar" | "none"))
    {
        return Ok(String::new());
    }
    let (name, printer) = row(id, tag, namespace)?;
    let bad = || format!("property {} needs a {printer:?} value", id.name());
    let text = match printer {
        Printer::Presence | Printer::InversePresence => {
            return match value.as_bool() {
                Some(v) if v == (printer == Printer::Presence) => Ok(format!(" {name}")),
                Some(_) => Ok(String::new()),
                None => Err(bad()),
            }
        }
        Printer::Boolean => value.as_bool().ok_or_else(bad)?.to_string(),
        Printer::Number => match value {
            PropValue::Int(n) => n.to_string(),
            PropValue::Float(n) if n.is_finite() => n.to_string(),
            _ => return Err(bad()),
        },
        _ => value.as_str().ok_or_else(bad)?.to_string(),
    };
    references(id, printer, &text, ids)?;
    if printer == Printer::Image {
        image_url(&text)?;
    } else if printer == Printer::Media {
        media_url(&text)?;
    } else if printer == Printer::Href {
        let sink = if namespace == super::nodes::SVG {
            crate::sanitize::UrlSink::SvgHref
        } else {
            crate::sanitize::UrlSink::Href
        };
        href_url_for(&text, sink)?;
    }
    let text = if matches!(printer, Printer::Image | Printer::Media) {
        plan.map_or_else(
            || crate::assets::url(&text),
            |p| crate::assets::url_for(p, &text),
        )
        .into_owned()
    } else if printer == Printer::Tokens {
        text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text
    };
    Ok(format!(" {name}=\"{}\"", super::escape(&text)))
}

fn references(id: PropId, printer: Printer, text: &str, ids: &[String]) -> Result<(), String> {
    if matches!(printer, Printer::Reference | Printer::References) {
        let names: Vec<_> = text.split_ascii_whitespace().collect();
        if printer == Printer::Reference && names.len() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        for name in names {
            if ids.iter().filter(|id| id.as_str() == name).count() != 1 {
                return Err(format!("property {} references unresolved or duplicate id {name}; give exactly one element that id", id.name()));
            }
        }
    }
    Ok(())
}

/// A live row uses native attribute semantics too. `null` removes a presence
/// attribute, while false ARIA states remain the string `false`.
fn expression(
    plan: &crate::plan::Plan,
    code: exact_plan::Code,
    id: PropId,
    value: &str,
    tag: &str,
    namespace: &str,
) -> Result<String, String> {
    if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) || id == PropId::ScrollDocument && value == "false"
    {
        return Ok("...{}".into());
    }
    if id == PropId::Href && namespace == super::nodes::HTML && crate::routes::enabled(plan) {
        let value = match serde_json::from_str::<String>(value) {
            Ok(raw) => {
                href_url(&raw)?;
                if raw.contains('#') {
                    plan.facts.fragment_href.set(true);
                }
                crate::resource::quote(&if crate::routes::is_path_href(&raw) {
                    crate::routes::href(plan, &raw)?
                } else {
                    raw
                })
            }
            Err(_) => {
                plan.facts.route_href.set(true);
                if !plan.facts.fragment_href.get() && crate::routes::fragment_link(plan, code) {
                    plan.facts.fragment_href.set(true);
                }
                format!("routeHref({value})")
            }
        };
        return Ok(format!("href:{value}"));
    }
    let (name, printer) = row(id, tag, namespace)?;
    if matches!(printer, Printer::Reference | Printer::References) {
        let text: String = serde_json::from_str(value)
            .map_err(|_| "id references need a constant target; author a stable id")?;
        for target in text.split_ascii_whitespace() {
            target_site(plan, None, target)?;
        }
    }
    let value = if matches!(printer, Printer::Presence | Printer::InversePresence) {
        let (yes, no) = if printer == Printer::Presence {
            ("\"\"", "null")
        } else {
            ("null", "\"\"")
        };
        match value {
            "true" => yes.into(),
            "false" => no.into(),
            _ => format!("({value}?{yes}:{no})"),
        }
    } else if printer == Printer::Tokens {
        match serde_json::from_str::<String>(value) {
            Ok(text) => {
                crate::resource::quote(&text.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
            }
            Err(_) => format!("String({value}).trim().split(/\\s+/).join(' ')"),
        }
    } else if printer == Printer::Image {
        match serde_json::from_str::<String>(value) {
            Ok(source) => {
                image_url(&source)?;
                crate::resource::quote(&crate::assets::url_for(plan, &source))
            }
            Err(_) => format!("$image({value})"),
        }
    } else if printer == Printer::Media {
        match serde_json::from_str::<String>(value) {
            Ok(source) => {
                media_url(&source)?;
                crate::resource::quote(&crate::assets::url_for(plan, &source))
            }
            Err(_) => format!("$media({value})"),
        }
    } else if printer == Printer::Href {
        let sink = if namespace == super::nodes::SVG {
            crate::sanitize::UrlSink::SvgHref
        } else {
            crate::sanitize::UrlSink::Href
        };
        match serde_json::from_str::<String>(value) {
            Ok(target) => {
                href_url_for(&target, sink)?;
                crate::resource::quote(&target)
            }
            Err(_) => format!("$href({value})"),
        }
    } else {
        value.into()
    };
    // Keep the established value/type spelling so unused features cost no bytes.
    let name = if matches!(name, "value" | "type") {
        name.into()
    } else if name.contains('-') {
        format!("'{name}'")
    } else {
        name.into()
    };
    Ok(format!("{name}:{value}"))
}

/// Sources from app data may name browser network URLs or relative paths.
/// Other schemes require a separate publication policy.
pub(crate) fn image_url(source: &str) -> Result<(), String> {
    if source.starts_with("symbol:") {
        return Err(format!("imageSource {source} has no licensed web symbol asset; supply licensed application SVG art or a browser image URL"));
    }
    match crate::sanitize::admit_url_scheme(source, crate::sanitize::UrlSink::ImageSrc, &[]) {
        Ok(()) => Ok(()),
        Err(crate::sanitize::UrlRefusal::ControlCharacter) => {
            Err("imageSource contains control characters; use a browser URL".into())
        }
        Err(_) => Err(format!("imageSource scheme in {source:?} is refused; use http, https, a raster base64 data:image/* URL, or a relative browser URL")),
    }
}

pub(crate) fn media_url(source: &str) -> Result<(), String> {
    match crate::sanitize::admit_url_scheme(source, crate::sanitize::UrlSink::MediaSrc, &[]) {
        Ok(()) => Ok(()),
        Err(crate::sanitize::UrlRefusal::ControlCharacter) => {
            Err("media src contains control characters; use a browser URL".into())
        }
        Err(_) => Err(format!(
            "media src scheme in {source:?} is refused; use http, https or a relative browser URL"
        )),
    }
}

pub(crate) fn href_url(source: &str) -> Result<(), String> {
    href_url_for(source, crate::sanitize::UrlSink::Href)
}

pub(crate) fn href_url_for(source: &str, sink: crate::sanitize::UrlSink) -> Result<(), String> {
    match crate::sanitize::admit_url_scheme(source, sink, &[]) {
        Ok(()) => Ok(()),
        Err(crate::sanitize::UrlRefusal::ControlCharacter) => {
            Err("href contains control characters; use a browser URL".into())
        }
        Err(_) => Err(format!("href scheme in {source:?} is refused; use http, https, mailto, tel or a relative browser URL")),
    }
}
pub(crate) fn binding(
    plan: &exact_plan::Plan,
    site: usize,
    id: PropId,
) -> Option<exact_plan::BindingsRow> {
    plan.node(exact_plan::NodesId(site as u32))
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .find(|b| b.kind == exact_plan::BindingKind::Prop && b.id == id as u16)
}
pub(crate) fn literal(plan: &Plan, site: usize, id: PropId) -> Option<String> {
    binding(plan, site, id)
        .and_then(|b| lower(plan, b.expr, &Scope::default()).ok())
        .and_then(|v| serde_json::from_str(&v).ok())
}

/// Maps internal `link window=` target sentinels lowered onto `PropId::Target`
/// (`LLP 1212.002` D3) to their public `data-route-window` attribute value.
pub(crate) fn exact_link_window(target: &str) -> Option<&'static str> {
    match target {
        "_exact_auto" => Some("auto"),
        "_exact_reuse" => Some("reuse"),
        "_exact_new" => Some("new"),
        _ => None,
    }
}

/// Ensures `noopener` is present in an anchor `rel` token list without duplicating
/// or clobbering authored tokens (`LLP 1212.002` D3).
pub(crate) fn merge_noopener(rel: Option<&str>) -> String {
    let mut tokens: Vec<&str> = rel
        .unwrap_or("")
        .split_ascii_whitespace()
        .filter(|t| !t.is_empty())
        .collect();
    if !tokens.iter().any(|t| t.eq_ignore_ascii_case("noopener")) {
        tokens.push("noopener");
    }
    tokens.join(" ")
}

pub(crate) fn has_prop(plan: &Plan, site: usize, id: PropId) -> bool {
    binding(plan, site, id).is_some()
}
/// Per-site attributes share the same declaration and value printer. References
/// select a lifetime before emission; a repeated target follows its row's key.
#[allow(clippy::too_many_arguments, reason = "Grouping adds a one-use type.")]
pub(crate) fn expression_scoped(
    plan: &crate::plan::Plan,
    site: usize,
    id: PropId,
    code: exact_plan::Code,
    value: &str,
    tag: &str,
    ns: &str,
    scope: &crate::expr::Scope,
    retained: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    if matches!(id, PropId::ScrollTop | PropId::ScrollLeft) {
        return Ok(format!("'{}':{}", id.name(), retained()?));
    }
    if let Disposition::AtSite(name, printer) = disposition(id) {
        return printer
            .present(plan, site, value.parse().ok())?
            .map(|text| Ok(format!("'{name}':{}", crate::resource::quote(&text))))
            .unwrap_or_else(|| Err(format!("property {} has no site value", id.name())));
    }
    if id == PropId::Destructive && tag == "button" && !destructive::uses_ink(plan, site) {
        return Ok("...{}".into());
    }
    if id == PropId::BackgroundMaterial {
        crate::expr::finite(plan, code, scope, &mut |value| match value.as_str() {
            Some("glass" | "sidebar" | "none") => Ok(String::new()),
            _ => Err("use an authored background-color for the web surface".into()),
        })?;
        return Ok("...{}".into());
    }
    if tag == "a" && ns == super::nodes::HTML {
        let target_lit = binding(plan, site, PropId::Target)
            .and_then(|b| crate::routes::split::literal_value(plan, b.expr));
        let has_rel = has_prop(plan, site, PropId::Rel);
        if id == PropId::Target {
            if let Some(mode) = target_lit.and_then(exact_link_window) {
                return Ok(if has_rel {
                    format!("target:'_blank','data-route-window':'{mode}'")
                } else {
                    format!("target:'_blank',rel:'noopener','data-route-window':'{mode}'")
                });
            }
            if target_lit.is_some_and(|t| t.eq_ignore_ascii_case("_blank")) {
                return Ok(if has_rel {
                    "target:'_blank'".into()
                } else {
                    "target:'_blank',rel:'noopener'".into()
                });
            }
            if !has_rel && target_lit.is_none() {
                let v = retained()?;
                return Ok(format!(
                    "...((t=>String(t).toLowerCase()==='_blank'?{{target:t,rel:'noopener'}}:{{target:t}})({v}))"
                ));
            }
        }
        if id == PropId::Rel
            && target_lit
                .is_some_and(|t| t.eq_ignore_ascii_case("_blank") || exact_link_window(t).is_some())
        {
            return match serde_json::from_str::<String>(value) {
                Ok(raw) => Ok(format!(
                    "rel:{}",
                    crate::resource::quote(&merge_noopener(Some(&raw)))
                )),
                Err(_) => {
                    let v = retained()?;
                    Ok(format!(
                        "rel:((v)=>/\\bnoopener\\b/i.test(v)?v:(v?v+' ':'')+'noopener')(String({v}??''))"
                    ))
                }
            };
        }
    }
    if id == PropId::Type
        && plan.router.is_some()
        && plan.node(exact_plan::NodesId(site as u32)).node_type
            == exact_kernel_style::NodeType::TextInput as u8
        && literal(plan, site, id).is_none()
    {
        let typ = binding(plan, site, id).ok_or("a changing input type needs a binding")?;
        crate::expr::finite(plan, typ.expr, scope, &mut |value| match value.as_str() {
            Some("text" | "password") => Ok(String::new()),
            _ => Err("a changing input type needs text or password in every arm".into()),
        })?;
    }
    if id == PropId::ImageSource && artwork::dynamic(plan, code) {
        return Ok(format!("src:$symbolSource({})", retained()?));
    }
    if id == PropId::ImageSource && tag == "svg" {
        let attributes = |source: &str| -> Result<String, String> {
            let (view_box, paths) = symbol(plan, source)?;
            let role = if has_prop(plan, site, PropId::AccessibilityRole) {
                ""
            } else {
                ",role:'img'"
            };
            let symbol = crate::grouped::symbol_mark(plan, site, source)
                .map(|(name, value)| format!(",'{name}':'{value}'"))
                .unwrap_or_default();
            Ok(format!(
                "viewBox:{},width:'1em',height:'1em'{role},'data-symbol':{}{symbol}",
                crate::resource::quote(&view_box),
                crate::resource::quote(&paths)
            ))
        };
        if let Ok(source) = serde_json::from_str::<String>(value) {
            return attributes(&source);
        }
        let (choices, _) = crate::expr::finite(plan, code, scope, &mut |value| {
            let source = value
                .as_str()
                .ok_or("a symbol needs a literal image source")?;
            Ok(format!("{{{}}}", attributes(source)?))
        })?;
        return Ok(format!("...({choices})"));
    }
    if matches!(
        disposition(id),
        Disposition::Attribute(_, Printer::Reference | Printer::References, _)
    ) {
        let (name, printer) = row(id, tag, ns)?;
        return idref::expression(plan, site, id, value, name, printer, scope, retained);
    }
    if id == PropId::Id {
        if let Some(name) = idref::repeated_id(plan, site) {
            return Ok(format!("id:{}", instance_id(plan, site, &name)));
        }
    }
    if id == PropId::AlertPart {
        let part: String =
            serde_json::from_str(value).map_err(|_| "alertPart needs a compiler literal")?;
        if part == "actions" {
            return Ok("...{}".into());
        }
        let name = idref::alert_id(plan, site)?;
        return Ok(if repeated_site(plan, site) {
            format!("id:{}", instance_id(plan, site, &name))
        } else {
            format!("id:{}", crate::resource::quote(&name))
        });
    }
    if id == PropId::AccessibilityLabel
        && literal(plan, site, PropId::AlertPart).as_deref() == Some("message")
    {
        return Ok("...{}".into());
    }
    let value = if matches!(
        disposition(id),
        Disposition::Elsewhere(_) | Disposition::Inert(_)
    ) {
        value.to_owned()
    } else {
        retained()?
    };
    let value = value.as_str();
    let mut out = expression(plan, code, id, value, tag, ns)?;
    if id == PropId::AccessibilityRole && value == "\"alertdialog\"" {
        for (attr, target) in alert_targets(plan, site)? {
            let name = idref::alert_id(plan, target)?;
            out.push_str(&format!(
                ",'{attr}':{}",
                if repeated_site(plan, target) {
                    instance_id(plan, target, &name)
                } else {
                    crate::resource::quote(&name)
                }
            ));
        }
    }
    if id == PropId::ImageSource {
        let loading = match default_loading(plan, site) {
            Some("eager") => "loading:'eager',",
            Some("lazy") => "loading:'lazy',",
            _ => "",
        };
        let dims = crate::img_dims::js_attrs(plan, site, tag);
        let decoding = if has_prop(plan, site, PropId::Decoding) {
            ""
        } else {
            "decoding:'async',"
        };
        out = format!("{loading}{decoding}{dims}{out}");
    }
    if id == PropId::AccessibilityLabel && tag == "img" {
        out = out.replacen("'aria-label':", "alt:", 1);
    }
    if id == PropId::AccessibilityLabel
        && tag == "svg"
        && plan.node(exact_plan::NodesId(site as u32)).node_type
            == exact_kernel_style::NodeType::Image as u8
        && !has_prop(plan, site, PropId::AccessibilityRole)
        && !has_prop(plan, site, PropId::AccessibilityElementsHidden)
    {
        match serde_json::from_str::<String>(value) {
            Ok(label) if !label.is_empty() => {}
            Ok(_) => out.push_str(",'aria-hidden':true"),
            Err(_) => out.push_str(&format!(",'aria-hidden':({value}==='')")),
        }
    }
    Ok(out)
}
/// Shared default `loading` hint for both static HTML and live VDOM JS (`LLP 1240.006` D2, `P11`):
/// explicit `loading` wins; otherwise literal `fetchpriority="high"` defaults to `"eager"`, else `"lazy"`.
pub(crate) fn default_loading(plan: &Plan, site: usize) -> Option<&'static str> {
    if has_prop(plan, site, PropId::Loading) {
        None
    } else if literal(plan, site, PropId::Fetchpriority).as_deref() == Some("high") {
        Some("eager")
    } else {
        Some("lazy")
    }
}

/// Record up to 2 visible literal `fetchpriority="high"` raster image URLs for `<link rel="preload">`.
pub(crate) fn record_hero_preload(
    plan: &Plan,
    site: usize,
    tag: &str,
    node: &exact_core_engine::SsrNode<'_>,
    preloads: &mut Vec<String>,
) {
    if tag != "img"
        || preloads.len() >= 2
        || node.props.str(PropId::Fetchpriority) != Some("high")
        || literal(plan, site, PropId::ImageSource).is_none()
    {
        return;
    }
    if let Some(raw) = node
        .props
        .str(PropId::ImageSource)
        .filter(|s| !s.is_empty() && !s.starts_with("symbol:"))
    {
        if image_url(raw).is_ok() {
            let resolved = crate::assets::url_for(plan, raw).into_owned();
            if !preloads.contains(&resolved) {
                preloads.push(resolved);
            }
        }
    }
}

fn alert_targets(
    plan: &crate::plan::Plan,
    site: usize,
) -> Result<Vec<(&'static str, usize)>, String> {
    let mut out = vec![];
    for (part, attr) in [
        ("title", "aria-labelledby"),
        ("message", "aria-describedby"),
    ] {
        let candidates: Vec<_> = (0..plan.nodes.len())
            .filter(|&i| {
                plan.node(exact_plan::NodesId(i as u32)).parent
                    == Some(exact_plan::NodesId(site as u32))
                    && literal(plan, i, PropId::AlertPart).as_deref() == Some(part)
            })
            .collect();
        if candidates.len() > 1 {
            return Err(format!(
                "alert {site} has duplicate {part} sites {candidates:?}; keep one marked part"
            ));
        }
        if let Some(&target) = candidates.first() {
            out.push((attr, target));
        }
    }
    Ok(out)
}
pub(crate) fn viewport_meta(plan: &Plan, fragment: bool) -> Result<String, (usize, String)> {
    let root = plan.nodes.iter().position(|node| node.parent.is_none());
    let mut content = String::new();
    for (prop, name, choices) in [
        (
            PropId::ViewportFit,
            "viewport-fit",
            ["auto", "contain", "cover"],
        ),
        (
            PropId::InteractiveWidget,
            "interactive-widget",
            ["resizes-content", "resizes-visual", "overlays-content"],
        ),
    ] {
        if fragment && prop == PropId::ViewportFit {
            continue;
        }
        let mut selected = None;
        for (site, node) in plan.nodes.iter().enumerate() {
            for binding in node
                .bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(|binding| {
                    binding.kind == exact_plan::BindingKind::Prop && binding.id == prop as u16
                })
            {
                if prop == PropId::InteractiveWidget && (fragment || root != Some(site)) {
                    return Err((
                        site,
                        format!("{name} belongs on the first root of a standalone document"),
                    ));
                }
                let value: String = lower(plan, binding.expr, &Scope::default())
                    .ok()
                    .and_then(|value| serde_json::from_str(&value).ok())
                    .ok_or_else(|| (site, format!("{name} needs constant document metadata")))?;
                if !choices.contains(&value.as_str())
                    || selected.as_ref().is_some_and(|old| old != &value)
                {
                    return Err((
                        site,
                        format!(
                            "{name} conflicts or has an invalid value {value:?}; choose one of {}",
                            choices.join(", ")
                        ),
                    ));
                }
                selected = Some(value);
            }
        }
        if let Some(value) = selected {
            content.push_str(&format!(",{name}={value}"));
        }
    }
    Ok(content)
}

pub(crate) fn attribute_at(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
    node: exact_core_engine::SsrNode<'_>,
    id: PropId,
    value: &PropValue,
    (tag, ns): (&str, &str),
    ids: &MountedIds,
) -> Result<String, String> {
    if tag == "input"
        && id == PropId::Type
        && value.as_str() == Some("file")
        && !plan.facts.modules.file_picker
    {
        return Err(super::nodes::FILE_INPUT.into());
    }
    if id == PropId::Value && matches!(tag, "select" | "textarea") {
        return Ok(String::new());
    }
    let (site, path) = runner
        .view_site_path(node.id)
        .ok_or("property has no plan site")?;
    let site = site.0 as usize;
    if let Disposition::AtSite(name, printer) = disposition(id) {
        return Ok(printer
            .present(plan, site, value.as_bool())?
            .map(|text| format!(" {name}=\"{}\"", super::escape(&text)))
            .unwrap_or_default());
    }
    if id == PropId::Destructive && tag == "button" && !destructive::uses_ink(plan, site) {
        return Ok(String::new());
    }
    if id == PropId::ImageSource
        && node.style.mask.has(exact_kernel_style::StyleId::TintColor)
        && !value.as_str().is_some_and(|s| s.starts_with("symbol:"))
    {
        return Err(RASTER_TINT.into());
    }
    if id == PropId::ImageSource && value.as_str().is_some_and(|s| s.starts_with("symbol:")) {
        let (view_box, _) = symbol(plan, value.as_str().unwrap())?;
        let hidden = has_prop(plan, site, PropId::AccessibilityLabel)
            && node
                .props
                .str(PropId::AccessibilityLabel)
                .is_none_or(str::is_empty)
            && !has_prop(plan, site, PropId::AccessibilityRole)
            && !has_prop(plan, site, PropId::AccessibilityElementsHidden);
        let symbol = crate::grouped::symbol_mark(plan, site, value.as_str().unwrap())
            .map(|(name, value)| format!(" {name}=\"{value}\""))
            .unwrap_or_default();
        return Ok(format!(
            " viewBox=\"{}\" width=\"1em\" height=\"1em\"{}{}{symbol}",
            super::escape(&view_box),
            if has_prop(plan, site, PropId::AccessibilityRole) {
                ""
            } else {
                " role=\"img\""
            },
            if hidden { " aria-hidden=\"true\"" } else { "" }
        ));
    }
    let target_id = |target: usize, name: &str| -> Result<String, String> {
        if idref::repeated_id(plan, target).is_none() {
            return Ok(name.into());
        }
        let by_site = ids.by_site.get_or_init(|| {
            let mut index = std::collections::BTreeMap::<_, Vec<_>>::new();
            for (view, site, path) in runner.view_sites_all() {
                index.entry(site.0 as usize).or_default().push((view, path));
            }
            index
        });
        let found: Vec<_> = by_site
            .get(&target)
            .into_iter()
            .flatten()
            .filter_map(|(view, scope)| path.starts_with(scope).then_some(*view))
            .collect();
        if found.len() != 1 {
            return Err(format!("id reference {name:?} from site {site} matches {} instances of target site {target}; keep exactly one in this row",found.len()));
        }
        Ok(format!("{name}@{:?}", found[0]))
    };
    if let Disposition::Attribute(_, printer @ (Printer::Reference | Printer::References), _) =
        disposition(id)
    {
        let (name, _) = row(id, tag, ns)?;
        let text = value.as_str().ok_or("id references need text")?;
        if printer == Printer::Reference && text.split_ascii_whitespace().count() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        if plan.facts.mounted_refs {
            return Ok(format!(
                " data-exact-ref-{name}=\"{}\"",
                super::escape(text)
            ));
        }
        let resolved = text
            .split_ascii_whitespace()
            .map(|name| target_id(idref::reference_target(plan, site, id, name)?, name))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(format!(
            " {name}=\"{}\"",
            super::escape(&resolved.join(" "))
        ));
    }
    if id == PropId::Id && idref::repeated_id(plan, site).is_some() {
        return Ok(format!(
            " id=\"{}\"",
            super::escape(&format!(
                "{}@{:?}",
                value.as_str().ok_or("id needs text")?,
                node.id
            ))
        ));
    }
    if id == PropId::AlertPart {
        if value.as_str() == Some("actions") || node.props.str(PropId::Id).is_some() {
            return Ok(String::new());
        }
        return Ok(format!(
            " id=\"{}\"",
            target_id(site, &format!("_exact_alert_{site}"))?
        ));
    }
    if id == PropId::AccessibilityLabel
        && literal(plan, site, PropId::AlertPart).as_deref() == Some("message")
    {
        return Ok(String::new());
    }
    let mut out = attribute_with_plan(Some(plan), id, value, tag, ns, &ids.names)?;
    if id == PropId::AccessibilityRole && value.as_str() == Some("alertdialog") {
        for (attr, target) in alert_targets(plan, site)? {
            let name = idref::alert_id(plan, target)?;
            out.push_str(&format!(
                " {attr}=\"{}\"",
                super::escape(&target_id(target, &name)?)
            ));
        }
    }
    if id == PropId::ImageSource {
        let loading = match default_loading(plan, site) {
            Some("eager") => " loading=\"eager\"",
            Some("lazy") => " loading=\"lazy\"",
            _ => "",
        };
        let dims = crate::img_dims::html_attrs(plan, site, tag);
        let decoding = if has_prop(plan, site, PropId::Decoding) {
            ""
        } else {
            " decoding=\"async\""
        };
        out = format!("{loading}{decoding}{dims}{out}");
    }
    if id == PropId::AccessibilityLabel && tag == "img" {
        out = out.replacen(" aria-label=", " alt=", 1);
    }
    Ok(out)
}

pub(crate) fn image_runtime(plan: &Plan) -> String {
    asset_runtime(plan, crate::sanitize::image_runtime_js(), "$imageAssets")
}
pub(crate) fn media_runtime(plan: &Plan) -> String {
    asset_runtime(plan, crate::sanitize::media_runtime_js(), "$mediaAssets")
}
fn asset_runtime(plan: &Plan, base: String, name: &str) -> String {
    if plan.facts.asset_urls.is_empty() {
        return base;
    }
    let urls = serde_json::to_string(&*plan.facts.asset_urls).unwrap();
    let table = crate::sanitize::escape_inline_script(&urls);
    let guard = base.replacen(
        "return s;}",
        &format!(
            "const p=s.replace(/^\\//,''),i=p.search(/[?#]/),k=i<0?p:p.slice(0,i);return Object.hasOwn({name},k)?'/'+{name}[k]+(i<0?'':p.slice(i)):s;}}"
        ),
        1,
    );
    format!("const {name}={table};{guard}")
}
pub(crate) fn href_runtime() -> String {
    crate::sanitize::href_runtime_js(&[])
}

#[path = "symbol.rs"]
pub(crate) mod artwork;
pub(crate) use artwork::symbol;

pub(crate) const RASTER_TINT: &str = "style tint_color on browser images needs a template image mask; use a symbol or inline SVG with currentColor";

#[cfg(test)]
#[path = "image_hint_tests.rs"]
mod image_hint_tests;

pub(crate) fn stepped_range(plan: &Plan, site: usize) -> bool {
    literal(plan, site, PropId::Type).as_deref() == Some("range")
}
pub(crate) fn range_min(plan: &Plan, site: usize, scope: &Scope) -> Result<String, String> {
    let Some(binding) = binding(plan, site, PropId::Min) else {
        return Ok("0".into());
    };
    let value = lower(plan, binding.expr, scope)?;
    if let Ok(text) = serde_json::from_str::<String>(&value) {
        let mut props = exact_kernel_style::PropList::new();
        props.set(PropId::Min, text.into());
        return Ok(exact_kernel_style::Range::of(&props).min.to_string());
    }
    crate::expr::Helper::Number.require(plan);
    Ok(format!("($num(String({value}))??0)"))
}
