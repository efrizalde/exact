//! Literal owner clearance (LLP 1263.001 D2).

/// The physical edges whose controller or docked keyboard clearance is waived.
#[derive(Clone, Copy, Default)]
pub struct Ignore {
    /// Top, right, bottom and left in bit order.
    pub container: u8,
    /// Only a docked keyboard intersects the bottom edge.
    pub keyboard: bool,
    /// Move the original box to the lower edge instead of growing it.
    pub align_bottom: bool,
}

impl Ignore {
    /// Read an ignore list. An omitted region selects both, an omitted edge all.
    pub fn parse(words: &str) -> Option<Self> {
        let mut regions = 0;
        let mut edges = 0;
        let mut tokens = words.split_ascii_whitespace();
        let mut align_bottom = false;
        while let Some(word) = tokens.next() {
            if word == "align" {
                if tokens.next() != Some("bottom") || tokens.next().is_some() {
                    return None;
                }
                align_bottom = true;
                break;
            }
            let (mask, bit) = match word {
                "container" => (&mut regions, 1),
                "keyboard" => (&mut regions, 2),
                "top" => (&mut edges, 1),
                "right" => (&mut edges, 2),
                "bottom" => (&mut edges, 4),
                "left" => (&mut edges, 8),
                _ => return None,
            };
            if *mask & bit != 0 {
                return None;
            }
            *mask |= bit;
        }
        if regions == 0 && edges == 0 {
            return None;
        }
        if edges == 0 {
            edges = 15;
        }
        if align_bottom && edges != 4 {
            return None;
        }
        Some(Self {
            align_bottom,
            container: if regions == 2 { 0 } else { edges },
            keyboard: regions != 1 && edges & 4 != 0,
        })
    }

    /// Physical container edges in the low nibble, then keyboard and alignment.
    pub fn bits(self) -> u16 {
        u16::from(self.container)
            | (u16::from(self.keyboard) << 4)
            | (u16::from(self.align_bottom) << 5)
    }

    /// Legacy bare edge lists apply to the container alone. The newer
    /// shorthand always writes an explicit region into the plan.
    pub fn from_plan(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::default()),
            "none" => Some(Self {
                container: 15,
                ..Default::default()
            }),
            _ => {
                let mut policy = Self::parse(value)?;
                policy.keyboard &= value.split_ascii_whitespace().any(|w| w == "keyboard");
                Some(policy)
            }
        }
    }
}

/// The per-port properties that share the native inset writer (LLP 1123 D14).
pub const SCROLL_PROPERTIES: [crate::PropId; 5] = [
    crate::PropId::ScrollInsetAdjustment,
    crate::PropId::ScrollIndicatorAdjustment,
    crate::PropId::ScrollContentInset,
    crate::PropId::ScrollVerticalIndicatorInsets,
    crate::PropId::ScrollHorizontalIndicatorInsets,
];

/// Per-view margin inputs. Physical and directional declarations are alternatives.
pub const MARGIN_PROPERTIES: [crate::PropId; 4] = [
    crate::PropId::LayoutMargins,
    crate::PropId::DirectionalLayoutMargins,
    crate::PropId::PreservesSuperviewLayoutMargins,
    crate::PropId::InsetsLayoutMarginsFromSafeArea,
];

/// A native choice or signed insets in declaration order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InsetValue {
    /// Restore the host default.
    Unset,
    /// Host policy ordinal, starting at one.
    Policy(u32),
    /// Four physical or directional edge lengths.
    Edges([f32; 4]),
}

/// Parse the same language for literal declarations and reactive updates.
pub fn inset_value(prop: crate::PropId, value: &str) -> Option<InsetValue> {
    use crate::PropId::*;
    let value = value.trim();
    if value == "unset"
        && (SCROLL_PROPERTIES.contains(&prop)
            || MARGIN_PROPERTIES.contains(&prop)
            || prop == RespectsSystemMinimumLayoutMargins)
    {
        return Some(InsetValue::Unset);
    }
    let policy = |names: &[&str]| {
        names
            .iter()
            .position(|name| *name == value)
            .map(|i| InsetValue::Policy(i as u32 + 1))
    };
    match prop {
        ScrollInsetAdjustment => policy(&["automatic", "scrollable-axes", "always", "never"]),
        ScrollIndicatorAdjustment => policy(&["auto", "none"]),
        PreservesSuperviewLayoutMargins
        | InsetsLayoutMarginsFromSafeArea
        | RespectsSystemMinimumLayoutMargins => policy(&["true", "false"]),
        LayoutMargins
        | DirectionalLayoutMargins
        | ScrollContentInset
        | ScrollVerticalIndicatorInsets
        | ScrollHorizontalIndicatorInsets => {
            let points = matches!(prop, LayoutMargins | DirectionalLayoutMargins);
            let mut edges = [0.; 4];
            let mut count = 0;
            for token in value.split_ascii_whitespace() {
                let number = token.strip_suffix("px").unwrap_or(token);
                let length = number.parse::<f32>().ok()?;
                if !length.is_finite() || (!points && length != 0. && number == token) {
                    return None;
                }
                *edges.get_mut(count)? = length;
                count += 1;
            }
            let [t, r, b, l] = edges;
            Some(InsetValue::Edges(match count {
                1 => [t; 4],
                2 => [t, r, t, r],
                3 => [t, r, b, r],
                4 => [t, r, b, l],
                _ => return None,
            }))
        }
        _ => None,
    }
}
