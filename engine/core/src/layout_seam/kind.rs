//! Box layout kinds and schema-derived default control sizes.
use crate::style_ir::named;

/// Fixed intrinsic size of a native control button in 1/64 px units.
pub const fn native_button_size() -> [i32; 2] {
    named::BUTTON_SIZE
}

/// Qualified `buttonStyles` ordinals for LLP 1258.004. An omitted style uses plain.
pub const fn measured_button_ordinal(style: u32) -> Option<u32> {
    match style {
        0 => Some(1),
        1 | 6 | 8..=12 => Some(style),
        _ => None,
    }
}

/// Fixed default intrinsic size of a form control leaf in 1/64 px units.
pub const fn form_control_size(kind: LayoutKind) -> Option<[i32; 2]> {
    match kind {
        LayoutKind::Checkbox => Some(named::CONTROL_SIZES[0]),
        LayoutKind::Switch => Some(named::CONTROL_SIZES[1]),
        LayoutKind::Select => Some(named::CONTROL_SIZES[2]),
        LayoutKind::Range => Some(named::CONTROL_SIZES[3]),
        LayoutKind::File => Some(named::CONTROL_SIZES[4]),
        LayoutKind::Date => Some(named::CONTROL_SIZES[5]),
        LayoutKind::Time => Some(named::CONTROL_SIZES[6]),
        LayoutKind::DateTimeLocal => Some(named::CONTROL_SIZES[7]),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum LayoutKind {
    Container,
    Text,
    Field,
    Button,
    AbsentText,
    TextArea,
    Scroll,
    /// CSS button container (Pressable without href), laid out via `ButtonFrame`.
    ButtonBox,
    /// Indeterminate progress control (`type="progress"` without value/start): 20×20 points.
    Progress,
    /// Determinate progress bar (`type="progress"` with value/start): 10em×1em, border-box.
    ProgressBar,
    /// A native metadata record that has no box in the layout.
    Metadata,
    /// A pressable carrying an `href` destination: lays out as a container, distinct from
    /// `Container` so clearing `href` restores `ButtonBox` only on pressables.
    Link,
    /// A replaced image box whose natural size and ratio enter layout when known.
    Image,
    /// A native modal dialog laid out out-of-flow in its own viewport containing block.
    Dialog,
    /// A replaced SVG viewport whose child vector shapes do not enter box layout.
    Svg,
    /// HTML table parts (`table`, `caption`, `thead`, `tbody`, `tfoot`, `tr`, `th`/`td`).
    Table,
    TableCaption,
    TableHead,
    TableBody,
    TableFoot,
    TableRow,
    TableCell,
    /// A top-layer popover laid out out-of-flow in its own viewport containing block (`fit-content`).
    Popover,
    WebView,
    Canvas,
    /// A replaced video box (`<video>`) with HTML default object size 300×150.
    Video,
    /// An app-owned or package-owned native view leaf (`LLP 1024`).
    NativeView,
    /// Native form control leaves sized from schema control metrics (`LLP 1069.001`).
    Checkbox,
    Switch,
    Select,
    Range,
    File,
    Date,
    Time,
    DateTimeLocal,
}

impl LayoutKind {
    /// Every kind a plan or a wire can mount, in wire order.
    pub const ALL: [Self; 35] = [
        Self::Container,
        Self::Text,
        Self::Field,
        Self::Button,
        Self::AbsentText,
        Self::TextArea,
        Self::Scroll,
        Self::ButtonBox,
        Self::Progress,
        Self::ProgressBar,
        Self::Metadata,
        Self::Link,
        Self::Image,
        Self::Dialog,
        Self::Svg,
        Self::Table,
        Self::TableCaption,
        Self::TableHead,
        Self::TableBody,
        Self::TableFoot,
        Self::TableRow,
        Self::TableCell,
        Self::Popover,
        Self::WebView,
        Self::Canvas,
        Self::Video,
        Self::NativeView,
        Self::Checkbox,
        Self::Switch,
        Self::Select,
        Self::Range,
        Self::File,
        Self::Date,
        Self::Time,
        Self::DateTimeLocal,
    ];

    pub fn is_form_control(self) -> bool {
        matches!(
            self,
            Self::Checkbox
                | Self::Switch
                | Self::Select
                | Self::Range
                | Self::File
                | Self::Date
                | Self::Time
                | Self::DateTimeLocal
        )
    }

    pub fn is_top_layer(self) -> bool {
        matches!(self, Self::Dialog | Self::Popover)
    }

    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Field | Self::AbsentText | Self::TextArea
        )
    }

    /// Whether this box participates in HTML table formation.
    pub fn is_table_part(self) -> bool {
        matches!(
            self,
            Self::Table
                | Self::TableCaption
                | Self::TableHead
                | Self::TableBody
                | Self::TableFoot
                | Self::TableRow
                | Self::TableCell
        )
    }

    /// Whether boxes of this kind cannot hold general layout children.
    pub fn is_leaf(self) -> bool {
        self.is_text()
            || self.is_form_control()
            || matches!(
                self,
                Self::Progress
                    | Self::ProgressBar
                    | Self::Image
                    | Self::WebView
                    | Self::Video
                    | Self::NativeView
            )
    }

    /// Whether `self` can hold `child` in the layout tree: any non-leaf container,
    /// a `Select` holding `<option>` children (ignored by layout like captions), or
    /// a `Text`/`AbsentText` paragraph holding nested inline `Text`/`AbsentText` runs.
    pub fn accepts_child(self, child: Self) -> bool {
        !self.is_leaf()
            || self == Self::Select
            || (matches!(self, Self::Text | Self::AbsentText)
                && matches!(child, Self::Text | Self::AbsentText))
    }

    pub(crate) fn wire(n: u32) -> Option<Self> {
        Self::ALL.get(n as usize).copied()
    }
}
