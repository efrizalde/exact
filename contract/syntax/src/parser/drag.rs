//! Authored drag paths and target offers (LLP 1172.025.000 §1.7).
use super::*;
use crate::VisitSpans;

impl Parser<'_> {
    pub(super) fn offer_step(&mut self, target: String, span: Span) -> R<Step> {
        let drop = self.at_ident("drop");
        self.next();
        let mut offer = DragOffer::default();
        loop {
            if self.at_ident("item") {
                self.next();
                offer.items.push((
                    self.str_lit("the item type")?,
                    self.str_lit("the item data")?,
                ));
            } else if self.at_ident("file") {
                self.next();
                let file = self.str_lit("a file path")?;
                if file.is_empty() {
                    return self.err("syntax-expected-step", "an offered file needs a path");
                }
                offer.files.push(file);
            } else if self.at_ident("text") && offer.text.is_none() {
                self.next();
                offer.text = Some(self.str_lit("the offered text")?);
            } else if self.at_ident("url") && offer.url.is_none() {
                self.next();
                offer.url = Some(self.str_lit("the offered URL")?);
            } else {
                break;
            }
        }
        if offer == DragOffer::default() {
            return self.err(
                "syntax-expected-step",
                "offer at least one item, file, text or url",
            );
        }
        let offer = Box::new(offer);
        let form = if drop {
            let refused = self.at_ident("refused");
            if refused {
                self.next();
            }
            TapForm::Drop { offer, refused }
        } else {
            TapForm::DragEnter(offer)
        };
        self.newline()?;
        Ok(Step::Tap {
            target,
            form,
            modifiers: String::new(),
            span,
        })
    }

    pub(super) fn drag_step(&mut self, target: String, span: Span) -> R<Step> {
        self.next();
        // `drag to "B" [at x y]` (LLP 1094 D12) or `drag dx dy`.
        let (dx, dy, to) = if self.at_ident("to") {
            self.next();
            let to = self.str_lit("the testId the drag ends on")?;
            let at = if self.at_ident("at") {
                self.next();
                let x = self.step_number("the end's x in the node's box")?;
                let y = self.step_number("the end's y in the node's box")?;
                Some((x, y))
            } else {
                None
            };
            (0.0, 0.0, Some((to, at)))
        } else {
            let dx = self.step_number("the drag's dx in points")?;
            let dy = self.step_number("the drag's dy in points")?;
            (dx, dy, None)
        };
        let mut first = DragLeg::default();
        let mut path = Vec::new();

        let (mut press, mut from, mut mouse, mut into) = (None, None, false, None);
        while let TokenKind::Ident(word) = self.peek_kind().clone() {
            self.next();
            if word == "then" && to.is_none() && path.len() < 7 {
                path.push(DragLeg {
                    dx: self.step_number("the next horizontal displacement")?,
                    dy: self.step_number("the next vertical displacement")?,
                    ..Default::default()
                });

                continue;
            }
            let initial = path.is_empty();
            let leg = path.last_mut().unwrap_or(&mut first);
            if !leg.during.is_empty() {
                return self.err(
                    "syntax-expected-step",
                    "`during` ends a move, followed only by `then`",
                );
            }
            match word.as_str() {
                "mouse" if initial && !mouse => mouse = true,
                "into" if initial && into.is_none() => {
                    self.expect_word("keyboard")?;
                    into = Some("keyboard".into());
                }
                "from" if initial && from.is_none() => {
                    from = Some((
                        self.step_number("the start's x in the node's box")?,
                        self.step_number("the start's y in the node's box")?,
                    ));
                }
                "press" if initial && press.is_none() => {
                    press = Some(self.step_number("milliseconds")?)
                }
                "hold" if leg.hold.is_none() => leg.hold = Some(self.step_number("milliseconds")?),
                "over" if leg.over.is_none() => leg.over = Some(self.step_number("milliseconds")?),
                "during" => leg.during = self.drag_observations()?,
                _ => {
                    return self.err(
                        "syntax-expected-step",
                        format!("unexpected or repeated `{word}` in this drag move"),
                    )
                }
            }
        }
        self.newline()?;
        Ok(Step::Drag {
            target,
            dx,
            dy,
            to,
            from,
            mouse,
            into,
            press,
            over: first.over,
            hold: first.hold,
            during: first.during,
            path,
            span,
        })
    }

    fn drag_observations(&mut self) -> R<Vec<DuringOp>> {
        let mut ops = Vec::new();
        let mut assertions = 0;
        while let TokenKind::Str(op) = self.peek_kind().clone() {
            let span = self.next().span;
            if op.contains(['\n', '\r']) {
                return self.err(
                    "syntax-expected-step",
                    "each drag observation takes one line",
                );
            }
            if during_read(&op) {
                ops.push(DuringOp::Read(op));
                continue;
            }
            if op.split_whitespace().next() != Some("expect") || assertions == 32 {
                return self.err(
                    "syntax-expected-step",
                    "use a read, clock or up to 32 expectations per move",
                );
            }
            let input = op.trim();
            let tokens = Lexer::tokenize(input, 1).map_err(|e| SyntaxError { span, ..e.into() })?;
            let mut nested = Parser::for_file(tokens, input);
            let mut step = nested.step().map_err(|e| SyntaxError { span, ..e })?;
            if !matches!(nested.peek_kind(), TokenKind::Eof)
                || !matches!(
                    step,
                    Step::ExpectState { .. } | Step::ExpectTree { .. } | Step::ExpectText { .. }
                )
            {
                return self.err(
                    "syntax-expected-step",
                    "expected one state, tree or text assertion",
                );
            }
            step.visit_spans(&mut |s| *s = span);
            ops.push(DuringOp::Expect(Box::new(step)));
            assertions += 1;
        }
        if ops.is_empty() {
            return self.err(
                "syntax-expected-step",
                "`during` needs a quoted observation",
            );
        }
        Ok(ops)
    }
}

/// A drag's `during` op is a read or the clock, not a second finger.
/// A filmed screenshot (`over … every`) loops on the clock.
fn during_read(op: &str) -> bool {
    let mut words = op.split_whitespace();
    let Some(head) = words.next() else {
        return false;
    };
    matches!(
        head,
        "tree" | "layout" | "state" | "logs" | "screenshot" | "clock"
    ) && !(head == "screenshot" && words.nth(1) == Some("over"))
}
