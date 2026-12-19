//! Exhaustive source-range traversal for compiler-owned AST transformations.

use crate::anatomy::{Anatomy, Mark, PartDecl};
use crate::members::{Deferred, Members, MembersLine};
use crate::params::{ComponentParam, ParamAttr, ParamValue, Params};
use crate::parser::SyntaxError;
use crate::tool::{Consequence, Tool};
use crate::{ast::*, sequence::Sequence, ModuleDecl, ModuleKind, PlatformWords, Span};

/// Visit every source range, without changing the AST's non-location fields.
/// Destructuring is exhaustive so new syntax must account for its locations.
pub trait VisitSpans {
    /// Apply `visit` to each range, including nested expressions and types.
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span));
}

impl VisitSpans for DuringOp {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Read(_) => (),
            Self::Expect(step) => step.visit_spans(visit),
        }
    }
}

impl VisitSpans for Span {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        visit(self);
    }
}
impl<T: VisitSpans> VisitSpans for Vec<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        for item in self {
            item.visit_spans(visit);
        }
    }
}

impl<T: VisitSpans> VisitSpans for Option<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        if let Some(item) = self {
            item.visit_spans(visit);
        }
    }
}

impl<T: VisitSpans> VisitSpans for Box<T> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        (**self).visit_spans(visit);
    }
}
impl<A: VisitSpans, B: VisitSpans> VisitSpans for (A, B) {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        self.0.visit_spans(visit);
        self.1.visit_spans(visit);
    }
}
impl<A: VisitSpans, B: VisitSpans, C: VisitSpans> VisitSpans for (A, B, C) {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        self.0.visit_spans(visit);
        self.1.visit_spans(visit);
        self.2.visit_spans(visit);
    }
}

impl<K: VisitSpans + Ord, V: VisitSpans> VisitSpans for std::collections::BTreeMap<K, V> {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        *self = std::mem::take(self)
            .into_iter()
            .map(|(mut key, mut value)| {
                key.visit_spans(visit);
                value.visit_spans(visit);
                (key, value)
            })
            .collect();
    }
}

macro_rules! leaves {
    ($($ty:ty),* $(,)?) => { $(
        impl VisitSpans for $ty {
            fn visit_spans(&mut self, _: &mut impl FnMut(&mut Span)) {}
        }
    )* };
}
leaves!(
    FetchCheck,
    String,
    Box<str>,
    bool,
    f64,
    u16,
    [u16; 2],
    u32,
    usize,
    BinOp,
    IdCarrier,
    StateComparison,
    LayoutOperand,
    UnOp,
    TaskKind,
    MutationMode,
    TapForm,
    PropertyKind,
    ParamValue,
    ModuleKind,
    ViewEvents,
    Consequence,
    CollectionOp,
    RouteParamKindAst,
    SourceProfile,
    OutcomeVariant,
    MatchPattern,
    crate::members::Splice,
    &'static str
);

impl VisitSpans for VNextSyntax {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        for expr in self.prop_defaults.values_mut() {
            expr.visit_spans(visit);
        }
        for v in self.enum_vocabs.values_mut() {
            v.span.visit_spans(visit);
        }
        for r in &mut self.refinements {
            r.span.visit_spans(visit);
        }
        for f in self.fragments.values_mut() {
            f.params.visit_spans(visit);
            f.body.visit_spans(visit);
            f.span.visit_spans(visit);
        }
        for c in self.chrome.values_mut() {
            c.title.visit_spans(visit);
            c.tab_bar.visit_spans(visit);
            c.bar.visit_spans(visit);
            c.span.visit_spans(visit);
        }
        for a in &mut self.asserts {
            a.lhs.visit_spans(visit);
            a.rhs.visit_spans(visit);
            a.span.visit_spans(visit);
        }
        for sc in &mut self.assert_scenarios {
            sc.args.visit_spans(visit);
            for step in &mut sc.steps {
                match step {
                    crate::ast::vnext::AssertStep::Do { args, span, .. } => {
                        args.visit_spans(visit);
                        span.visit_spans(visit);
                    }
                    crate::ast::vnext::AssertStep::Expect { lhs, rhs, span } => {
                        lhs.visit_spans(visit);
                        rhs.visit_spans(visit);
                        span.visit_spans(visit);
                    }
                }
            }
            sc.span.visit_spans(visit);
        }
        for p in &mut self.previews {
            p.options.visit_spans(visit);
            p.provides.visit_spans(visit);
            p.body.visit_spans(visit);
            p.span.visit_spans(visit);
        }
        if let Some(app) = &mut self.app {
            app.span.visit_spans(visit);
            for cap in &mut app.capabilities {
                match cap {
                    AppCapability::Http(_, s)
                    | AppCapability::Routes(s)
                    | AppCapability::Timers(s)
                    | AppCapability::Storage(s)
                    | AppCapability::Named(_, s) => s.visit_spans(visit),
                }
            }
        }
        self.holes.visit_spans(visit);
        for ty in self.source_shapes.values_mut() {
            ty.visit_spans(visit);
        }
        for d in &mut self.data_decls {
            d.ty.visit_spans(visit);
            if let Some(expr) = &mut d.inline_expr {
                expr.visit_spans(visit);
            }
            d.span.visit_spans(visit);
            d.path_span.visit_spans(visit);
        }
    }
}

macro_rules! structs {
    ($($ty:ident { $($field:ident),* $(,)? })*) => { $(
        impl VisitSpans for $ty {
            fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
                let Self { $($field),* } = self;
                $($field.visit_spans(visit);)*
            }
        }
    )* };
}
structs! {
    FetchAssertion { prefix, method, check }
    NameSpans { extents, names, sources, margin_values, expressions, collections, vnext }
    CollectionSyntax { declarations, writes, reads }
    CollectionDecl { name, shape, shape_span, key, key_kw_span, second_key, order, descending, order_served, order_span, span, origin_span, served, partition, key_span, field_paths }
    CollectionPartition { span }
    CollectionFieldPath { field, field_span, pointer, pointer_span }
    ServedFrom { source, span, arguments }
    CollectionWrite { action, target, target_span, op, op_span, result }
    File { names, routes, uses, fonts, sounds, shapes, enums, styles, decorations, decoration_scopes, atoms, atom_scopes, keyframes, timelines, color_profiles, theme, design, package_designs, library, library_packages, fns, sources, modules, view_events, tests, properties, launch, components, members, deferred }
    KeyframesDecl { name, frames, span }
    TimelineDecl { name, span }
    ColorProfileDecl { name, attrs, span }
    ThemeDecl { entries, span }
    DesignSource { path, home, text, source_id, bindable, package, root }
    KeyframeDecl { selectors, attrs, span }
    RoutesDecl { slot, fields, rows, redirects, span }
    RouteDecl { name, pattern, parent, tab, notfound, split, presentation, component, path_params, query_params, guard, fields, span }
    RoutePathParamDecl { name, kind, span }
    RouteQueryParamDecl { name, kind, default_value, identity, span }
    RouteRedirectDecl { from_pattern, typed_params, to_route, status, span }
    RouteGuardDecl { condition, redirect_to, span }
    FontDecl { name, faces, span }
    SoundDecl { source, span }
    FontFaceDecl { weight, italic, source, span }
    DragLeg { dx, dy, over, hold, during }
    TestDecl { name, hosts, steps, span }
    PropertyDecl { span, kind, name, lines }
    PropertyLine { span, form }
    FnDecl { name, params, ret, body, span }
    SourceDecl { name, params, profile, shape, lines, span }
    SourceLine { key, words, span }
    ModuleDecl { name, declared, package, extension, kind, options, words, answers, args, raised, hold, budget, handler, live, request, sync, data_only, imported, view_only, substitute, span }
    PlatformWords { platform, package, words }
    UseDecl { names, path, span }
    UseName { name, alias, span }
    StyleDecl { name, base, params, attrs, reduced_motion, span }
    ShapeDecl { name, fields, span }
    EnumDecl { name, variants, span }
    VariantDecl { name, fields, span }
    OutcomeSubject { name, is_mutation, gate }
    EnumMatchArm { pattern, body, span }
    ViewMatchArm { pattern, body, span }
    StmtMatchArm { pattern, body, span }
    Field { name, ty, span }
    Component { name, props, injects, provides, slot, states, persist, derives, resources,
        mutations, actions, tools, requires, properties, tasks, sequences, view, params, anatomy, members, span }
    RequiresClause { expr, span }
    Tool { name, consequence, additive, idempotent, closed, description, action, returns, fails,
        available, span }
    Members { lines, props, outer }
    Deferred { name, if_action, in_block, error }
    SyntaxError { id, message, span }
    MembersLine { path, at, span }
    Anatomy { parts, marks }
    PartDecl { name, groups, span }
    Mark { part, span, node, own }
    Params { identity, package, root, list }
    ComponentParam { name, kind, default, default_span, attrs, span }
    ParamAttr { name, value, span }
    Sequence { name, gate, key, tracks, options, ended, span }
    Persist { name, span }
    Binding { name, expr, span }
    ResourceDecl { name, source, args, identity, shape, placeholder, each, pages, transient, keep, gate, span }
    ResourcePages { cursor, cursor_ty, page, params, prev, next, max_pages, span }
    ResourceEach { item, list, key, span }
    Placeholder { source, args, span }
    MutationDecl { name, shape, mode, refreshes, then, failed, span }
    Param { name, ty, span }
    Action { name, params, requires, body, span }
    Task { name, kind, gate, key, timer, options, span }
    Attr { name, value, span, written }
}

impl VisitSpans for ExpressionRanges {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        for (id, mut ranges) in std::mem::take(&mut self.0) {
            ranges.visit_spans(visit);
            let id = if let Some((start, _)) = ranges.first() {
                start.source_id
            } else {
                // Expressionless files still reserve their source IDs for merges.
                let mut start = Span::at(1, 1, 1, id);
                visit(&mut start);
                start.source_id
            };
            self.0.insert(id, ranges);
        }
    }
}

macro_rules! record_variants {
    ($ty:ident { $($variant:ident { $($field:ident),* $(,)? }),* $(,)? }) => {
        impl VisitSpans for $ty {
            fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
                match self { $(
                    Self::$variant { $($field),* } => { $($field.visit_spans(visit);)* }
                )* }
            }
        }
    };
}
record_variants! {
    Step {
        Tap { target, form, modifiers, span }, TapRefusal { target, form, modifiers, span }, Drag { target, dx, dy, to, from, mouse, into, press, over, hold, during, path, span },
        Size { width, height, span }, At { location, span }, Epoch { value, span }, TimeZone { zone, span },
        Stored { name, value, span },
        Locale { tag, span }, Prefer { name, value, span }, Seed { seed, span }, Fresh { seed, span }, BeforeData { span },
        AnswerFetch { prefix, method, status, headers, body, span }, FailFetch { prefix, kind, times, span }, FailCall { source, kind, times, span }, PassFetch { prefix, span }, Request { method, path, body, persona, status, span }, Type { target, text, append, span }, TypeRefusal { target, text, append, span }, Key { target, key, phase, duration, span },
        Pick { target, paths, span }, Authorize { cancel, span }, Clipboard { target, edit, text, span },
        Clock { arg, span }, Reload { span }, Close { span }, Back { span }, Resize { width, height, span }, Screenshot { path, span }, ExpectRefusal { target, span }, ExpectTree { target, present, span }, ExpectDisabled { target, disabled, span }, ExpectFocused { target, span },
        Fold { degrees, span }, Rotate { orientation, span }, KeyboardHeight { points, span }, AwaitKeyboard { overlap, span },
        ExpectLayout { target, dimension, comparison, value, tolerance, span },
        ExpectDrag { target, kind, present, value, name, span },
        ExpectName { target, value, span },
        ExpectText { target, value, span }, ExpectState { name, comparison, value, span },
        ExpectSound { src, present, at, gain, ends, playback_rate, pan, by, span },
        ExpectMediaSession { field, value, span }, ExpectMediaSessionAction { action, present, span },
        Midi { step, span }, ExpectWakelock { held, span },
        Perf { steps, span }, ExpectPerf { subject, target, at_most, value, span }, ExpectFetch { assertion, span },
        ExpectRequest { method, url, body, span }, ExpectNoRequests { span }, ExpectNoFailures { span },
    }
}
impl VisitSpans for crate::FetchFailure {
    fn visit_spans(&mut self, _: &mut impl FnMut(&mut Span)) {}
}

impl VisitSpans for crate::CallFailure {
    fn visit_spans(&mut self, _: &mut impl FnMut(&mut Span)) {}
}

// MIDI's test steps carry no spans of their own.
impl VisitSpans for crate::MidiStep {
    fn visit_spans(&mut self, _: &mut impl FnMut(&mut Span)) {}
}
record_variants! {
    Stmt {
        Let { name, expr, span }, Assign { target, expr, span }, Command { name, args, span },
        Send { target, source, args, span }, Refresh { target, span },
        More { target, span }, Retry { target, span },
        If { cond, then, otherwise, span }, Match { subject, some, none, span },
        MatchArms { subject, outcome, arms, span },
        Call { action, args, body, authored, curried, binding, span },
    }
}
impl VisitSpans for Node {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Element {
                tag: _,
                positional,
                attrs,
                children,
                span,
                instance: _,
            } => {
                positional.visit_spans(visit);
                attrs.visit_spans(visit);
                children.visit_spans(visit);
                visit(span);
            }
            Self::Use {
                name: _,
                args,
                children,
                span,
            } => {
                args.visit_spans(visit);
                children.visit_spans(visit);
                visit(span);
            }
            Self::Children { span } | Self::Empty(span) | Self::Hole(span) => visit(span),
            Self::Slot { name: _, span } => visit(span),
            Self::When {
                tag: _,
                cond,
                then,
                otherwise,
                span,
            } => {
                cond.visit_spans(visit);
                then.visit_spans(visit);
                otherwise.visit_spans(visit);
                visit(span);
            }
            Self::Each {
                tag: _,
                var: _,
                index: _,
                list,
                key,
                body,
                span,
            } => {
                list.visit_spans(visit);
                key.visit_spans(visit);
                body.visit_spans(visit);
                visit(span);
            }
            Self::Match {
                tag: _,
                subject,
                some,
                none,
                span,
            } => {
                subject.visit_spans(visit);
                some.visit_spans(visit);
                none.visit_spans(visit);
                visit(span);
            }
            Self::MatchArms {
                tag: _,
                subject,
                outcome,
                arms,
                span,
            } => {
                subject.visit_spans(visit);
                outcome.visit_spans(visit);
                arms.visit_spans(visit);
                visit(span);
            }
            Self::Let {
                name: _,
                value,
                body,
                span,
            } => {
                value.visit_spans(visit);
                body.visit_spans(visit);
                visit(span);
            }
            Self::WithStyle { attrs, body, span } => {
                attrs.visit_spans(visit);
                body.visit_spans(visit);
                visit(span);
            }
            Self::Section {
                name: _,
                attrs,
                when,
                body,
                span,
            } => {
                attrs.visit_spans(visit);
                when.visit_spans(visit);
                body.visit_spans(visit);
                visit(span);
            }
        }
    }
}
impl VisitSpans for TypeExpr {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Enum(_, span)
            | Self::Id(_, _, span)
            | Self::Named(_, span)
            | Self::Infer(span) => visit(span),
            Self::Option(inner, span)
            | Self::List(inner, span)
            | Self::BoundedList(inner, _, span) => {
                inner.visit_spans(visit);
                visit(span);
            }
            Self::Action(params, span) => {
                params.visit_spans(visit);
                visit(span);
            }
        }
    }
}

impl VisitSpans for TemplatePart {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Text(_) => {}
            Self::Expr(expr) => expr.visit_spans(visit),
        }
    }
}

impl VisitSpans for Expr {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        match self {
            Self::Number(_, span)
            | Self::Str(_, span)
            | Self::Bool(_, span)
            | Self::None(span)
            | Self::Hole(span)
            | Self::Ident(_, span) => visit(span),
            Self::Template(parts, span) => {
                parts.visit_spans(visit);
                visit(span);
            }
            Self::Typed(inner, ty, span) => {
                inner.visit_spans(visit);
                ty.visit_spans(visit);
                visit(span);
            }
            Self::NamedArg(_, inner, span)
            | Self::Some(inner, span)
            | Self::Member(inner, _, span)
            | Self::Unary(_, inner, span)
            | Self::OutcomeIs {
                subject: inner,
                span,
                ..
            }
            | Self::ParseId {
                expr: inner, span, ..
            } => {
                inner.visit_spans(visit);
                visit(span);
            }
            Self::Call(_, args, span)
            | Self::List(args, span)
            | Self::EnumVariant { args, span, .. } => {
                args.visit_spans(visit);
                visit(span);
            }
            Self::RecordUpdate { base, fields, span } => {
                base.visit_spans(visit);
                fields.visit_spans(visit);
                visit(span);
            }
            Self::Binary(_, lhs, rhs, span) => {
                lhs.visit_spans(visit);
                rhs.visit_spans(visit);
                visit(span);
            }
            Self::Ternary(cond, then, otherwise, span) => {
                cond.visit_spans(visit);
                then.visit_spans(visit);
                otherwise.visit_spans(visit);
                visit(span);
            }
            Self::Match {
                subject,
                var: _,
                some,
                none,
                span,
            } => {
                subject.visit_spans(visit);
                some.visit_spans(visit);
                none.visit_spans(visit);
                visit(span);
            }
            Self::EnumMatch {
                subject,
                outcome,
                arms,
                span,
            } => {
                subject.visit_spans(visit);
                outcome.visit_spans(visit);
                arms.visit_spans(visit);
                visit(span);
            }
            Self::Let {
                name: _,
                value,
                body,
                span,
            } => {
                value.visit_spans(visit);
                body.visit_spans(visit);
                visit(span);
            }
            Self::Arrow {
                params: _,
                body,
                span,
            } => {
                body.visit_spans(visit);
                visit(span);
            }
        }
    }
}

impl Step {
    /// Where: the step's line.
    pub fn span(&self) -> Span {
        match self {
            Step::Tap { span, .. }
            | Step::TapRefusal { span, .. }
            | Step::Drag { span, .. }
            | Step::Size { span, .. }
            | Step::At { span, .. }
            | Step::Stored { span, .. }
            | Step::Epoch { span, .. }
            | Step::TimeZone { span, .. }
            | Step::Locale { span, .. }
            | Step::Prefer { span, .. }
            | Step::Seed { span, .. }
            | Step::Fresh { span, .. }
            | Step::BeforeData { span }
            | Step::AnswerFetch { span, .. }
            | Step::FailFetch { span, .. }
            | Step::FailCall { span, .. }
            | Step::PassFetch { span, .. }
            | Step::Request { span, .. }
            | Step::Type { span, .. }
            | Step::TypeRefusal { span, .. }
            | Step::Key { span, .. }
            | Step::Pick { span, .. }
            | Step::Authorize { span, .. }
            | Step::Clipboard { span, .. }
            | Step::Clock { span, .. }
            | Step::Reload { span, .. }
            | Step::Close { span }
            | Step::Back { span }
            | Step::Rotate { span, .. }
            | Step::Fold { span, .. }
            | Step::KeyboardHeight { span, .. }
            | Step::AwaitKeyboard { span, .. }
            | Step::ExpectLayout { span, .. }
            | Step::Resize { span, .. }
            | Step::Screenshot { span, .. }
            | Step::ExpectRefusal { span, .. }
            | Step::ExpectTree { span, .. }
            | Step::ExpectDisabled { span, .. }
            | Step::ExpectFocused { span, .. }
            | Step::ExpectDrag { span, .. }
            | Step::ExpectText { span, .. }
            | Step::ExpectName { span, .. }
            | Step::ExpectState { span, .. }
            | Step::ExpectWakelock { span, .. }
            | Step::ExpectSound { span, .. }
            | Step::Midi { span, .. }
            | Step::ExpectMediaSession { span, .. }
            | Step::ExpectMediaSessionAction { span, .. }
            | Step::Perf { span, .. }
            | Step::ExpectPerf { span, .. }
            | Step::ExpectFetch { span, .. }
            | Step::ExpectRequest { span, .. }
            | Step::ExpectNoRequests { span }
            | Step::ExpectNoFailures { span } => *span,
        }
    }
}

impl VisitSpans for PropertyForm {
    fn visit_spans(&mut self, visit: &mut impl FnMut(&mut Span)) {
        if let PropertyForm::Expr(expr) = self {
            expr.visit_spans(visit);
        }
    }
}
