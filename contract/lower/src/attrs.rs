//! Attribute-to-binding/handler lowering for [`Lowerer`].

use crate::{
    err, expr, fields, lint, native, prop_row, shorthands, style_row, svg, symbols, tags, values,
    FontUse, LowerError, Lowerer,
};
use contract_syntax::{Attr, Expr};
use contract_types::{Scope, Ty};
use exact_kernel_style::StyleId;
use exact_plan::{asm::Asm, BindingsRow, Code, EventKind};

/// Compile a positional `PropId` expression into `Code`, emitting `Stdlib::ToString` when
/// `PropId::Text` receives a `Ty::Number` (`LLP 1259.001`).
pub(super) fn compile_positional_prop(
    l: &mut Lowerer<'_>,
    tag: &str,
    expr: &Expr,
    prop: exact_kernel_style::PropId,
    scope: &Scope,
    locals: u16,
) -> Result<exact_plan::Code, LowerError> {
    let (mut asm, mut depth) = (Asm::new(), locals);
    let ty = expr::compile(l, &mut asm, expr, scope, &mut depth)?;
    values::check_prop_value(&l.cx, tag, expr, expr.span(), prop, &ty)?;
    if prop == exact_kernel_style::PropId::Text && ty == Ty::Number {
        asm.call(exact_plan::Stdlib::ToString);
    }
    Ok(l.b.code(asm))
}

// A uniform inset and radius can both vary with the card. Bind the two
// numbers directly so a live update never constructs or parses CSS.
fn lift_geometry(a: &Attr) -> Option<(Expr, Expr)> {
    use contract_syntax::TemplatePart;
    let mut values = Vec::new();
    let mut shape = String::new();
    match &a.value {
        Expr::Str(s, _) if !s.contains('@') => shape.push_str(s),
        Expr::Template(parts, _) => {
            for part in parts {
                match part {
                    TemplatePart::Text(text) if !text.contains('@') => shape.push_str(text),
                    TemplatePart::Expr(expr) => {
                        shape.push('@');
                        values.push(expr);
                    }
                    _ => return None,
                }
            }
        }
        _ => return None,
    }
    let mut values = values.into_iter();
    let mut pixels = |word: &str| {
        let raw = if word == "0" {
            word
        } else {
            word.strip_suffix("px")?
        };
        if raw == "@" {
            return values.next().cloned();
        }
        let n = raw.parse::<f32>().ok()?;
        n.is_finite().then_some(Expr::Number(f64::from(n), a.span))
    };
    let body = shape.trim().strip_prefix("inset(")?.strip_suffix(')')?;
    let mut words = body.split_ascii_whitespace();
    let inset = pixels(words.next()?)?;
    let radius = match words.next() {
        None => Expr::Number(0., a.span),
        Some("round") => pixels(words.next()?)?,
        _ => return None,
    };
    if words.next().is_some() || matches!(radius, Expr::Number(n, _) if n < 0.) {
        return None;
    }
    Some((inset, radius))
}

// Only result arms name sizes. A guard can compare arbitrary strings, including "regular".
fn canonical_control_size(value: &mut Expr) {
    match value {
        Expr::Str(word, _) if word == "regular" => *word = "medium".into(),
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => {
            canonical_control_size(yes);
            canonical_control_size(no);
        }
        Expr::EnumMatch { arms, .. } => {
            for arm in arms {
                canonical_control_size(&mut arm.body);
            }
        }
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => canonical_control_size(body),
        _ => {}
    }
}

// Inlining leaves a typed `none` where an optional prop was omitted. Emit
// the literal fallback alone for `??` and for a match that clears the row.
// Keep the original attribute for validation and source locations.
fn style_fallback(value: &Expr) -> Option<&Expr> {
    let Expr::Match {
        subject,
        var,
        some,
        none,
        ..
    } = value
    else {
        return None;
    };
    let absent = matches!(&**subject, Expr::Typed(e, ..) if matches!(**e, Expr::None(_)));
    let identity = matches!(&**some, Expr::Ident(name, _) if name == var);
    let clear = matches!(**some, Expr::None(_));
    (absent && (identity || clear) && matches!(**none, Expr::Str(..))).then_some(none)
}

impl Lowerer<'_> {
    fn encode_drag_list(
        &mut self,
        field: &str,
        span: contract_syntax::Span,
        ty: &Ty,
        asm: &mut Asm,
        depth: &mut u16,
    ) -> Result<(), LowerError> {
        if !matches!(ty, Ty::List(t) | Ty::BoundedList(t, _) if matches!(**t, Ty::String | Ty::Unknown))
        {
            return err(
                "lower-attr-type",
                format!("{field} takes a list of strings"),
                span,
            );
        }
        // Each string owns its terminator so [] and [""] stay distinct.
        let end = asm.label();
        asm.each_item(exact_plan::Opcode::Map, end);
        let base = crate::next_local(depth, span)?;
        crate::next_local(depth, span)?;
        asm.load_local(base);
        asm.call(exact_plan::Stdlib::EncodeURIComponent);
        asm.str(self.b.str("\n"));
        asm.simple(exact_plan::Opcode::Concat);
        asm.place(end);
        asm.str(self.b.str(""));
        asm.call(exact_plan::Stdlib::Join);
        Ok(())
    }

    fn bind_transfer(
        &mut self,
        a: &Attr,
        scope: &Scope,
        locals: u16,
        bindings: &mut Vec<BindingsRow>,
    ) -> Result<(), LowerError> {
        use exact_kernel_style::PropId::*;
        const GUIDE: &str =
            "use DataTransfer(text=...) with optional html, pictures for html and paired type and data, or DataTransfer(files=..., names=...)";
        let Expr::Call(name, fields, _) = &a.value else {
            return err("lower-attr-value", GUIDE, a.span);
        };
        if name != "DataTransfer" {
            return err("lower-attr-value", GUIDE, a.span);
        }
        let mut seen = Vec::new();
        for field in fields {
            let Expr::NamedArg(key, value, span) = field else {
                return err("lower-attr-value", GUIDE, field.span());
            };
            let Some((_, prop)) = crate::vocab::TRANSFER_FIELDS
                .into_iter()
                .find(|(name, _)| *name == key)
            else {
                return err(
                    "lower-attr-value",
                    format!("unsupported transfer field `{key}`, {GUIDE}"),
                    *span,
                );
            };
            if seen.contains(&prop) {
                return err(
                    "lower-attr-value",
                    format!("duplicate transfer field `{key}`"),
                    *span,
                );
            }
            seen.push(prop);
            let code = if matches!(prop, TransferPictures | TransferFiles | TransferNames) {
                let (mut asm, mut depth) = (Asm::new(), locals);
                let ty = expr::compile(self, &mut asm, value, scope, &mut depth)?;
                self.encode_drag_list(key, *span, &ty, &mut asm, &mut depth)?;
                self.b.code(asm)
            } else {
                compile_positional_prop(self, &a.name, value, prop, scope, locals)?
            };
            bindings.push(prop_row(prop, code, a.written));
        }
        let files = seen.contains(&TransferFiles) || seen.contains(&TransferNames);
        let valid = if files {
            seen.len() == 2 && seen.contains(&TransferFiles) && seen.contains(&TransferNames)
        } else {
            seen.contains(&TransferText)
                && (!seen.contains(&TransferPictures) || seen.contains(&TransferHtml))
                && seen.contains(&TransferType) == seen.contains(&TransferData)
        };
        if !valid {
            return err("lower-attr-value", GUIDE, a.span);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attr(
        &mut self,
        tag: &str,
        control: Option<&str>,
        a: &Attr,
        scope: &Scope,
        locals: u16,
        bindings: &mut Vec<BindingsRow>,
        handlers: &mut Vec<(EventKind, exact_plan::ActionsId, Vec<Code>)>,
        surface: &mut Option<exact_plan::SurfacesId>,
        surface_instance: Option<u32>,
        font: &[FontUse],
    ) -> Result<(), LowerError> {
        match a.name.as_str() {
            "decorations" => return self.bind_decorations(tag, a, scope, locals, bindings),
            "atoms" => return self.bind_atoms(a, scope, locals, bindings),
            "atomFaces" => return self.bind_atom_faces(a, scope, locals, bindings),
            "keep-mounted" => return self.bind_keep_mounted(a, scope, locals, bindings),
            "navigationTabAccessory" => {
                // Bind `navigationTabAccessory=true` (or dynamic bool expression) onto the carried
                // `ToolbarPlacement` string prop (`"tab-accessory"` vs `""`) without altering the
                // kernel `SCHEMA_DIGEST` (LLP 1212).
                let expr = match &a.value {
                    Expr::Bool(true, span) => Expr::Str("tab-accessory".into(), *span),
                    Expr::Bool(false, span) => Expr::Str(String::new(), *span),
                    Expr::Str(s, span) if s == "tab-accessory" || s == "bottom" || s.is_empty() => {
                        Expr::Str(
                            if s.is_empty() {
                                String::new()
                            } else {
                                "tab-accessory".into()
                            },
                            *span,
                        )
                    }
                    Expr::Str(s, span) => {
                        return err(
                            "lower-attr-value",
                            format!(
                                "`navigationTabAccessory` takes a bool, \"tab-accessory\", \"bottom\", or \"\"; given \"{s}\""
                            ),
                            *span,
                        );
                    }
                    Expr::Number(_, span) => {
                        return err(
                            "lower-attr-value",
                            "`navigationTabAccessory` takes a bool expression or \"tab-accessory\"",
                            *span,
                        );
                    }
                    other => {
                        let (_, ty) = self.typed_code(other, scope, locals)?;
                        if ty != Ty::Bool {
                            return err(
                                "lower-attr-type",
                                format!("`navigationTabAccessory` expects a bool expression, got `{ty}`"),
                                a.span,
                            );
                        }
                        Expr::Ternary(
                            Box::new(other.clone()),
                            Box::new(Expr::Str("tab-accessory".into(), a.span)),
                            Box::new(Expr::Str(String::new(), a.span)),
                            a.span,
                        )
                    }
                };
                let (code, _) = self.typed_code(&expr, scope, locals)?;
                bindings.push(prop_row(
                    exact_kernel_style::PropId::ToolbarPlacement,
                    code,
                    a.written,
                ));
                return Ok(());
            }
            "window" if tag == "link" => {
                let sentinel = match &a.value {
                    Expr::Str(s, _) if s == "auto" => "_exact_auto",
                    Expr::Str(s, _) if s == "reuse" => "_exact_reuse",
                    Expr::Str(s, _) if s == "new" => "_exact_new",
                    _ => {
                        return err(
                            "lower-attr-value",
                            "`window` on `link` accepts \"auto\", \"reuse\", or \"new\"",
                            a.span,
                        );
                    }
                };
                let (code, _) =
                    self.typed_code(&Expr::Str(sentinel.into(), a.span), scope, locals)?;
                bindings.push(prop_row(
                    exact_kernel_style::PropId::Target,
                    code,
                    a.written,
                ));
                return Ok(());
            }
            _ => {}
        }
        let Some(mut target) = tags::attr_valued(&a.name, &a.value) else {
            return Err(lint::unknown_attr(tag, a));
        };
        // A reset that writes no row (`tags::attr_valued`).
        if matches!(target, tags::AttrTarget::Styles([])) {
            return Ok(());
        }
        if self.inherited_attr(a) {
            return Ok(());
        }
        crate::var_tokens::carried(&mut self.cx, a)?;
        if a.name == "-exact-menu" {
            crate::menus::check_menu_placement(tag, a)?;
        }
        // HTML's global `title` on any element but `head`: advisory text, the platform's
        // tooltip; `head`'s is the document's.
        if a.name == "title" && tag != "head" {
            target = tags::AttrTarget::Prop(exact_kernel_style::PropId::Title);
        }
        // @ref LLP 1024 D1 — `load` and `message` are a module's too.
        let module = native::is_module_tag(tag) && a.name != "sandbox";
        if (tag != "iframe"
            && matches!(a.name.as_str(), "sandbox" | "load" | "message")
            && !(tag == "canvas" && a.name == "message")
            && !(tag == "image" && a.name == "load")
            && !module)
            || (!matches!(tag, "iframe" | "video" | "audio") && a.name == "src")
        {
            // HTML's `img src`: an `image`'s source is its argument.
            if tag == "image" && a.name == "src" {
                return err(
                    "lower-attr-tag",
                    "write the source as the image's first argument, `image url`: an `image` takes no `src`",
                    a.span,
                );
            }
            return err(
                "lower-attr-tag",
                format!(
                    "`{}` belongs to {}, not `{tag}`",
                    a.name,
                    match a.name.as_str() {
                        "message" => "`iframe` or `canvas`",
                        "load" => "`iframe`, `image` or a native module",
                        _ => "`iframe`",
                    }
                ),
                a.span,
            );
        }
        // An SVG element's own attribute (a filter primitive's `mode`, `in`,
        // `values`…) does nothing on a box: refused by name rather than kept
        // as a prop no host reads.
        let svg_tag = svg::is_element(tag) || matches!(tag, "svg" | "text" | "tspan");
        if !svg_tag && !module && svg::svg_only_prop(&a.name) {
            return err(
                "lower-attr-tag",
                format!(
                    "`{}` is an SVG element's attribute; it does nothing on `{tag}`{}",
                    a.name,
                    lint::react_native(&a.name).unwrap_or_default()
                ),
                a.span,
            );
        }
        if let Some(why) = shorthands::text_box_trim_refusal(&a.name, tag, module)
            .or_else(|| fields::placeholder_refusal(&a.name, tag, control))
        {
            return err("lower-attr-tag", why, a.span);
        }
        if a.name == "alt" && tag != "image" {
            return err(
                "lower-attr-tag",
                format!("`alt` belongs to `image`, not `{tag}`; another element's accessible name is `aria-label`"),
                a.span,
            );
        }
        if !svg_tag && !module && a.name == "mask" {
            return err(
                "lower-attr-tag",
                "`mask` masks SVG elements so far; a box takes `mask-image` (a gradient)",
                a.span,
            );
        }
        // @ref LLP 1048.003 D1 — a document's metadata, and nothing else.
        let head_field =
            tags::HEAD_FIELDS.contains(&a.name.as_str()) && !(a.name == "title" && tag != "head");
        if head_field != (tag == "head") {
            return err(
                "lower-attr-tag",
                if head_field {
                    format!("`{}` belongs to `head`, not `{tag}`", a.name)
                } else {
                    format!(
                        "`head` takes only {}; `{}` is not one",
                        tags::HEAD_FIELDS.join(", "),
                        a.name
                    )
                },
                a.span,
            );
        }
        if let tags::AttrTarget::Prop(prop) = target {
            use exact_kernel_style::safe_area::{
                inset_value, MARGIN_PROPERTIES, SCROLL_PROPERTIES,
            };
            let scroll = SCROLL_PROPERTIES.contains(&prop);
            if scroll
                || MARGIN_PROPERTIES.contains(&prop)
                || prop == exact_kernel_style::PropId::RespectsSystemMinimumLayoutMargins
            {
                if scroll && !matches!(tag, "scroll" | "list") {
                    return err(
                        "lower-attr-tag",
                        format!("`{}` belongs to a scroll port", a.name),
                        a.span,
                    );
                }
                if let Expr::Str(word, _) = &a.value {
                    if inset_value(prop, word).is_none() {
                        let expected = match prop {
                            exact_kernel_style::PropId::ScrollInsetAdjustment => {
                                "automatic, scrollable-axes, always or never"
                            }
                            exact_kernel_style::PropId::ScrollIndicatorAdjustment => "auto or none",
                            exact_kernel_style::PropId::LayoutMargins
                            | exact_kernel_style::PropId::DirectionalLayoutMargins => {
                                "one to four point or px lengths"
                            }
                            _ if !scroll => "true or false",
                            _ => "one to four signed px lengths or zero",
                        };
                        return err(
                            "lower-attr-value",
                            format!("`{}` takes {expected}, or unset", a.name),
                            a.span,
                        );
                    }
                }
            }
        }
        if a.name == "document" && tag != "scroll" {
            return err(
                "lower-attr-tag",
                format!("`document` belongs to `scroll`, not `{tag}`"),
                a.span,
            );
        }
        // The page's HTTP status, known at compile time: a not-found view's
        // 404 or 410, or a view of failed data's 503 (LLP 1048.003 D1, LLP
        // 1048.000 D11).
        if a.name == "status"
            && !matches!(a.value, Expr::Number(n, _) if n == 404.0 || n == 410.0 || n == 503.0)
        {
            return err(
                "lower-attr-value",
                "`status` is 404, 410 or 503, as a literal: the page answers with it",
                a.span,
            );
        }
        // @ref LLP 1064 D6 — a native field shows its value as typed.
        if a.name == "text-transform" && matches!(tag, "input" | "textarea") {
            return err(
                "lower-attr-tag",
                format!("`text-transform` does not apply to `{tag}`: a field shows what was typed on every host (the web's form controls reset it too); transform the value instead"),
                a.span,
            );
        }
        if !tags::paragraph(tag)
            && !matches!(tag, "input" | "textarea")
            && a.name == "selectionchange"
        {
            return err(
                "lower-attr-tag",
                format!("`selectionchange` belongs to `text`: it reports the part of the reader's text selection inside one paragraph, not `{tag}`"),
                a.span,
            );
        }
        // @ref LLP 1045 D3 — `none` or `markdown`, styling a `text`'s or a
        // `textarea`'s own string; another word did nothing.
        if a.name == "markup" {
            if !tags::paragraph(tag) && tag != "textarea" {
                let message = format!("`markup` belongs to `text` (the reader) or `textarea` (the editor), not `{tag}`");
                return err("lower-attr-tag", message, a.span);
            }
        }
        match target {
            tags::AttrTarget::Shorthand => self.bind_shorthand(a, scope, locals, font, bindings)?,
            tags::AttrTarget::Flex => {
                for (index, row) in [StyleId::FlexGrow, StyleId::FlexShrink, StyleId::FlexBasis]
                    .into_iter()
                    .enumerate()
                {
                    let value = values::flex_component(&a.value, index)?;
                    let component = Attr { value, ..a.clone() };
                    let (code, ty) = self.typed_code(&component.value, scope, locals)?;
                    if index < 2 && ty.is_string() {
                        return err("lower-attr-type", "a computed `flex` must be a number, a literal CSS shorthand or a choice of literal shorthands; for a computed basis write the longhands, as in `flex-grow=1 flex-shrink=1 flex-basis=w`", a.span);
                    }
                    self.check_style(&component, &[row], &ty, font, scope)
                        .map_err(|e| crate::theme::shorthand_error(a, &component, e))?;
                    bindings.push(style_row(row, code, a.written));
                }
            }
            tags::AttrTarget::Styles(rows) => {
                use values::StyleSyntax;
                let syntax = values::style_syntax(&target);
                if syntax == StyleSyntax::FontFamily {
                    if self.family_token(a, scope, locals, bindings)? {
                        return Ok(());
                    }
                    let stacks = self.family_stacks(&a.value)?;
                    let (code, ty) = self.typed_code(&stacks, scope, locals)?;
                    // Validated literal choices contain stack ids or string clears.
                    let literal = Self::literal_family_arms(&a.value);
                    if ty != Ty::String
                        && !(literal && matches!(ty, Ty::Number | Ty::Unknown))
                        && !matches!(ty, Ty::Option(ref inner) if **inner == Ty::String)
                    {
                        return err("lower-attr-type", "`font-family` needs a string", a.span);
                    }
                    bindings.push(style_row(StyleId::FontFamily, code, a.written));
                    return Ok(());
                }
                // CSS's one-to-four-value box shorthands: a binding a side.
                if syntax == StyleSyntax::Sides {
                    let fns = &self.fns;
                    shorthands::computed_list(&a.name, &a.value, &|f| fns.get(f).map(|(_, b)| *b))?;
                    if let Some(sides) = shorthands::sides(&a.name, &a.value)? {
                        for (&row, value) in rows.iter().zip(sides) {
                            let (code, ty) = self.typed_code(&value, scope, locals)?;
                            let side = Attr { value, ..a.clone() };
                            self.check_style(&side, &[row], &ty, font, scope)
                                .map_err(|e| crate::theme::shorthand_error(a, &side, e))?;
                            bindings.push(style_row(row, code, a.written));
                        }
                        return Ok(());
                    }
                }
                // @ref LLP 1121 D3 — a duration or easing token is written into its `transition` or
                // `animation` before the codec reads it (the loader wrote a literal's in; this is an
                // expansion's), and a length token into grid tracks.
                let written = match syntax {
                    StyleSyntax::Motion => crate::motion::attrs(
                        std::slice::from_ref(a),
                        crate::theme::motion_tokens(&self.cx),
                    ),
                    StyleSyntax::Grid => values::grid_tokens(&self.cx, a).map(|g| vec![g]),
                    _ if *rows == [StyleId::ControlSize] => {
                        let mut attr = a.clone();
                        canonical_control_size(&mut attr.value);
                        Some(vec![attr])
                    }
                    _ => None,
                };
                let a = written.as_ref().map_or(a, |m| &m[0]);
                let code = if a.name == "-exact-safe-area-ignore" {
                    let (wire, _) = values::safe_area_ignore(&a.value)?;
                    self.typed_code(&wire, scope, locals)?.0
                } else if syntax == StyleSyntax::IntrinsicHeight {
                    let ty = contract_types::infer(&a.value, scope, &self.types.shapes)
                        .unwrap_or(Ty::Unknown);
                    self.check_style(a, rows, &ty, font, scope)?;
                    let wire_value = crate::containment::contain_intrinsic_height_wire(
                        &a.value, &a.name, a.span,
                    )?;
                    self.typed_code(&wire_value, scope, locals)?.0
                } else {
                    // Preserve a shared derive when it already supplies the whole binding.
                    let value = match style_fallback(&a.value) {
                        Some(fallback) if self.shared_expression(&a.value, scope)?.is_none() => {
                            fallback
                        }
                        _ => &a.value,
                    };
                    let (code, ty) =
                        self.typed_value(value, scope, locals, syntax == StyleSyntax::Motion)?;
                    self.check_style(a, rows, &ty, font, scope)?;
                    code
                };
                for &row in rows {
                    bindings.push(style_row(row, code, a.written));
                }
            }
            tags::AttrTarget::InvertedBoolProp(prop) => {
                // `not value`, compiled from the value itself.
                let (mut asm, mut depth) = (Asm::new(), locals);
                let ty = expr::compile(self, &mut asm, &a.value, scope, &mut depth)?;
                asm.simple(exact_plan::Opcode::Not);
                let code = self.b.code(asm);
                values::check_prop_value(&self.cx, &a.name, &a.value, a.span, prop, &ty)?;
                bindings.push(prop_row(prop, code, a.written));
            }
            tags::AttrTarget::Prop(prop) => {
                use exact_kernel_style::PropId;
                if prop == PropId::LiftInset {
                    let Some((inset, radius)) = lift_geometry(a) else {
                        return err(
                            "lower-attr-value",
                            "use inset(4px) or inset(-12px round 20px)",
                            a.span,
                        );
                    };
                    for (key, term) in [(prop, inset), (PropId::LiftRadius, radius)] {
                        let code =
                            compile_positional_prop(self, &a.name, &term, key, scope, locals)?;
                        bindings.push(prop_row(key, code, a.written));
                    }
                    return Ok(());
                }
                if prop == PropId::LiftBackground
                    && !matches!(&a.value, Expr::Str(s, _) if matches!(s.as_str(),
                    "auto" | "transparent" | "-exact-background" | "-exact-grouped-background"
                    | "-exact-secondary-grouped-background" | "-exact-tertiary-grouped-background"))
                {
                    return err(
                        "lower-attr-value",
                        "use auto, transparent or a supported background role",
                        a.span,
                    );
                }
                use values::PropSyntax;
                if matches!(
                    prop,
                    PropId::SmartQuotes | PropId::SmartDashes | PropId::TextReplacement
                ) && control != Some("field")
                    && tag != "textarea"
                {
                    return err(
                        "lower-attr-tag",
                        format!("`{}` belongs on a text input or textarea", a.name),
                        a.span,
                    );
                }
                let rewritten = match values::prop_syntax(&a.name, prop) {
                    PropSyntax::GlassGroup => Some(values::glass_group(&a.value)?),
                    PropSyntax::IntersectMargin => {
                        Some(crate::intersect::margin(&a.value, a.span)?)
                    }
                    PropSyntax::SplitWidth => values::split_width(&a.value),
                    PropSyntax::Symbol => symbols::roles(&mut self.cx, &a.value),
                    PropSyntax::AriaBool => values::aria_bool_literal(&a.value),
                    _ => None,
                };
                let value = rewritten.as_ref().unwrap_or(&a.value);
                let (mut asm, mut depth) = (Asm::new(), locals);
                let mut ty = expr::compile(self, &mut asm, value, scope, &mut depth)?;
                if prop == PropId::DropReject {
                    self.encode_drag_list(&a.name, a.span, &ty, &mut asm, &mut depth)?;
                    ty = Ty::String;
                }
                // @ref LLP 1125 D8 — `midiinputs=[…]` as the prop carries it, joined by newlines.
                if prop == exact_kernel_style::PropId::MidiInputs
                    && matches!(&ty, Ty::List(t) | Ty::BoundedList(t, _) if matches!(**t, Ty::String | Ty::Unknown))
                {
                    asm.str(self.b.str("\n"));
                    asm.call(exact_plan::Stdlib::Join);
                    ty = Ty::String;
                }
                values::check_prop_value(&self.cx, &a.name, value, a.span, prop, &ty)?;
                // ARIA's word-valued states; a bool is written as `true`/`false`.
                if (values::aria_words(prop).is_some_and(|(_, w)| values::aria_takes_bool(w))
                    && ty == Ty::Bool)
                    || (matches!(
                        prop,
                        exact_kernel_style::PropId::Text
                            | exact_kernel_style::PropId::NavigationKey
                    ) && ty == Ty::Number)
                {
                    asm.call(exact_plan::Stdlib::ToString);
                }
                // An enumerated attribute whose IDL attribute is a bool takes one, as its
                // words.
                if let (Ty::Bool, Some((yes, no))) = (&ty, values::bool_words(prop)) {
                    let word = |w: &str| Box::new(Expr::Str(w.into(), a.span));
                    let words = Expr::Ternary(Box::new(value.clone()), word(yes), word(no), a.span);
                    (asm, depth) = (Asm::new(), locals);
                    expr::compile(self, &mut asm, &words, scope, &mut depth)?;
                }
                let code = self.b.code(asm);
                bindings.push(prop_row(prop, code, a.written));
            }
            tags::AttrTarget::Surface => {
                if tag != "canvas" {
                    return err(
                        "lower-surface-tag",
                        format!("`surface` belongs to `canvas`, not `{tag}`"),
                        a.span,
                    );
                }
                *surface = Some(self.surface(&a.value, scope, locals, a.span, surface_instance)?);
            }
            tags::AttrTarget::Handler(event) => {
                self.handler(tag, event, control, a, scope, locals, handlers)?;
            }
            tags::AttrTarget::DataTransfer => self.bind_transfer(a, scope, locals, bindings)?,
            tags::AttrTarget::MediaMetadata => self.media_metadata(a, scope, locals, bindings)?,
        }
        Ok(())
    }
}

pub(super) fn check_owner_clearance(expanded: &[Attr]) -> Result<(), LowerError> {
    if let Some(a) = expanded
        .iter()
        .find(|a| a.name == "-exact-directional-layout-margins")
    {
        if expanded.iter().any(|b| b.name == "-exact-layout-margins") {
            return err(
                "lower-attr-value",
                "Choose either physical or directional layout margins on a view",
                a.span,
            );
        }
    }
    if let Some(a) = expanded
        .iter()
        .find(|a| a.name == "-exact-safe-area-ignore")
    {
        let (_, aligned) = values::safe_area_ignore(&a.value)?;
        if (aligned && expanded.iter().any(|b| b.name == "navigationKey"))
            || expanded
                .iter()
                .any(|b| matches!(b.name.as_str(), "navigationBack" | "-exact-safe-area"))
        {
            return err(
                "lower-attr-value",
                "Use one safe-area property on a route or descendant. Only descendants can align",
                a.span,
            );
        }
    }
    // @ref LLP 1123 D4 — the opt-out is a content owner's: a route or a
    // tab panel, whose host clears its chrome. On any other box it would
    // turn nothing off.
    if let Some(a) = expanded.iter().find(|a| a.name == "-exact-safe-area") {
        let owner = expanded.iter().any(|b| {
            b.name == "navigationKey"
                || (b.name == "role"
                    && matches!(&b.value, contract_syntax::Expr::Str(r, _) if r == "tabpanel"))
        });
        if !owner {
            return err(
                    "lower-attr-value",
                    format!("`{}` turns off a content owner's clearance of its chrome, so it goes on a route (a box with `navigationKey`) or a `tabpanel`; elsewhere pad with `var(--exact-safe-area-inset-*)`", a.name),
                    a.span,
                );
        }
    }
    Ok(())
}

pub(super) fn check_layout_pan(attrs: &[Attr]) -> Result<(), LowerError> {
    if let Some(cancel) = attrs.iter().find(|a| a.name == "pancancel") {
        if !attrs.iter().any(|a| a.name == "pan") || attrs.iter().any(|a| a.name == "gesture") {
            return err("lower-layout-pan-cancel",
                "`pancancel` needs a layout `pan` handler on the same element. Keep a gesture program on a separate element.", cancel.span);
        }
    }
    Ok(())
}
