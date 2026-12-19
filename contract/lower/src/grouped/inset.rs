//! The list chooses its sheet once, after class expansion (LLP 1245.000 S3).

use super::{err, m, n, s, style, Attr, LowerError, Span};

pub(crate) const CARD_INSET: &str = "cardInset";

#[derive(Clone, Copy)]
pub(crate) struct Sheet {
    pub style: &'static str,
    inset: Option<(f64, Span)>,
}

pub(crate) fn sheet(tag: &str, attrs: &[Attr]) -> Result<Option<Sheet>, LowerError> {
    let style = style(tag, attrs)?;
    let mut inset = None;
    if let Some(a) = attrs.iter().rev().find(|a| a.name == CARD_INSET) {
        if !matches!(style, Some("inset-grouped" | "grouped")) {
            return err(
                "lower-grouped-list",
                "`cardInset` sets the side margins of section cards. Use `list listStyle=\"inset-grouped\"` or remove `cardInset`.",
                a.span,
            );
        }
        let Some(value) =
            crate::values::numeric_literal(&a.value).filter(|v| *v >= 0. && v.is_finite())
        else {
            return err(
                "lower-grouped-list",
                "Write a nonnegative number literal such as `cardInset=8`, or omit `cardInset` for automatic margins.",
                a.span,
            );
        };
        inset = Some((value, a.span));
    }
    Ok(style.map(|style| Sheet {
        style,
        inset: inset.filter(|_| style == "inset-grouped"),
    }))
}

impl Sheet {
    pub(super) fn margin(self, side: &str, edge: &str, span: Span) -> Attr {
        match self.inset {
            Some((amount, source)) => n(side, amount, source),
            None => m(side, edge, span),
        }
    }

    pub(super) fn padding(self, side: &str, span: Span) -> Attr {
        if let Some((amount, source)) = self.inset {
            let value = exact_kernel_style::style::metrics::grouped_label(amount);
            return s(side, &value, source);
        }
        let edge = match self.style {
            "inset-grouped" => "label-inset",
            "grouped" => "label-inset-edge",
            _ => "label-inset-plain",
        };
        m(side, edge, span)
    }
}
