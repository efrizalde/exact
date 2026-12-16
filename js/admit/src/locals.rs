use oxc_allocator::Allocator;
use oxc_ast::AstKind;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use std::collections::HashSet;

// Origin segments can be incomplete JavaScript. Only exempt exact identifier
// spans when the entire segment parses and the binding resolves locally.
pub(crate) fn browser_name_locals(src: &str) -> HashSet<(usize, usize)> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return HashSet::new();
    }
    let built = SemanticBuilder::new()
        .with_build_nodes(true)
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !built.diagnostics.is_empty() {
        return HashSet::new();
    }
    let scoping = built.semantic.scoping();
    built
        .semantic
        .nodes()
        .iter()
        .filter_map(|node| {
            let span = match node.kind() {
                AstKind::BindingIdentifier(id) if super::is_foreign_global(&id.name) => id.span,
                AstKind::IdentifierReference(id)
                    if super::is_foreign_global(&id.name)
                        && id
                            .reference_id
                            .get()
                            .is_some_and(|r| scoping.get_reference(r).symbol_id().is_some()) =>
                {
                    id.span
                }
                _ => return None,
            };
            Some((span.start as usize, span.end as usize))
        })
        .collect()
}
