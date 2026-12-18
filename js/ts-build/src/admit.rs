use crate::{node_module_pkg, AdmitCounts, BuildError};
use exact_js_admit::{Bundle, GrantedCapabilities, ModuleOrigin};
use exact_js_prelude::check_forbidden_globals;

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ComputedMemberExpression, ExportNamedDeclaration, Expression, IdentifierReference, Statement,
    StaticMemberExpression,
};
use oxc_ast_visit::Visit;
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ops::Range;

fn malformed_map() -> BuildError {
    crate::bundle_error("invalid source map for the immediate bundler inputs")
}

fn decode_segment(segment: &str, offsets: &mut [i64; 5]) -> Option<usize> {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut value, mut shift, mut field) = (0i64, 0, 0);
    for byte in segment.bytes() {
        let digit = B64.iter().position(|&b| b == byte)? as i64;
        if shift > 30 {
            return None;
        }
        value |= (digit & 31) << shift;
        shift += 5;
        if digit & 32 == 0 {
            let n = value >> 1;
            let delta = if value & 1 == 0 { n } else { -n };
            let offset = offsets.get_mut(field)?;
            *offset = offset.checked_add(delta)?;
            if !(0..i64::from(u32::MAX)).contains(offset) || (field == 0 && delta < 0) {
                return None;
            }
            field += 1;
            value = 0;
            shift = 0;
        }
    }
    (shift == 0 && matches!(field, 1 | 4 | 5)).then_some(field)
}

#[derive(Deserialize)]
struct SourceMap {
    version: u8,
    sources: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    mappings: String,
}

fn decode_line_origins(
    map: &str,
    lines: &[&str],
    inputs: &[&str],
) -> Result<(Vec<ModuleOrigin>, Vec<Option<crate::Location>>), BuildError> {
    use ModuleOrigin::{AppAuthored, NodeModules};
    let map: SourceMap = serde_json::from_str(map).map_err(|_| malformed_map())?;
    if map.version != 3 {
        return Err(malformed_map());
    }
    let inputs: BTreeMap<_, _> = inputs
        .iter()
        .map(|&path| {
            let origin = if node_module_pkg(path).is_some() {
                NodeModules
            } else {
                AppAuthored
            };
            (path, origin)
        })
        .collect();
    let origins = map
        .sources
        .iter()
        .map(|path| inputs.get(path.as_str()).copied().ok_or_else(malformed_map))
        .collect::<Result<Vec<_>, _>>()?;
    let mut hints = vec![None; lines.len()];
    let mut locs: Vec<Option<crate::Location>> = vec![None; lines.len()];
    let mut offsets = [0; 5];
    for (line, segments) in map.mappings.split(';').enumerate() {
        if segments.is_empty() {
            continue;
        }
        let hint = hints.get_mut(line).ok_or_else(malformed_map)?;
        offsets[0] = 0;
        for segment in segments.split(',') {
            let fields = decode_segment(segment, &mut offsets).ok_or_else(malformed_map)?;
            let origin = if fields == 1 {
                AppAuthored
            } else {
                *origins.get(offsets[1] as usize).ok_or_else(malformed_map)?
            };
            if fields == 5 && map.names.get(offsets[4] as usize).is_none() {
                return Err(malformed_map());
            }
            if *hint != Some(AppAuthored) {
                *hint = Some(origin);
            }
            if fields >= 4 && locs[line].is_none() {
                if let Some(file) = map.sources.get(offsets[1] as usize) {
                    locs[line] = Some(crate::Location {
                        file: std::path::PathBuf::from(file),
                        line: (offsets[2] as u32) + 1,
                        col: (offsets[3] as u32) + 1,
                    });
                }
            }
        }
    }
    let mut next = AppAuthored;
    let next: Vec<_> = hints
        .iter()
        .zip(lines)
        .rev()
        .map(|(&hint, line)| {
            next = hint
                .or_else(|| (!line.trim().is_empty()).then_some(AppAuthored))
                .unwrap_or(next);
            next
        })
        .collect();
    let mut prev = AppAuthored;
    let resolved = hints
        .into_iter()
        .zip(lines)
        .zip(next.into_iter().rev())
        .map(|((hint, line), next)| {
            prev = hint.unwrap_or_else(|| {
                if line.trim().is_empty() && prev == NodeModules {
                    next
                } else {
                    AppAuthored
                }
            });
            prev
        })
        .collect();
    Ok((resolved, locs))
}

pub fn admit_bundle_with_origins(
    raw: &str,
    map: &str,
    inputs: &[&str],
    grants: GrantedCapabilities,
) -> Result<(String, bool, AdmitCounts), BuildError> {
    admit(raw, map, inputs, grants, &Default::default())
}

// The bundler emits its helpers before the first mapped line. Only name a
// helper when its declaration encloses the refusal in that unmapped prefix.
fn generated_helper(prefix: &str, byte: usize) -> Option<String> {
    if byte >= prefix.len() {
        return None;
    }
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, prefix, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    for stmt in &parsed.program.body {
        let Statement::VariableDeclaration(vars) = stmt else {
            continue;
        };
        for decl in &vars.declarations {
            if (decl.span.start as usize..decl.span.end as usize).contains(&byte)
                && decl.init.as_ref().is_some_and(Expression::is_function)
            {
                let name = &decl.id.get_binding_identifier()?.name;
                return name
                    .starts_with("__")
                    .then(|| format!("generated helper `{name}`"));
            }
        }
    }
    None
}

fn admit(
    bundle_mjs: &str,
    sourcemap_json: &str,
    immediate_inputs: &[&str],
    grants: GrantedCapabilities,
    mounts: &crate::snapshot::SourceMounts,
) -> Result<(String, bool, AdmitCounts), BuildError> {
    let lines: Vec<&str> = bundle_mjs.split_inclusive('\n').collect();
    let (origins, locs) = decode_line_origins(sourcemap_json, &lines, immediate_inputs)?;
    let mut counts = AdmitCounts {
        sourcemap_lines: lines.len(),
        ..Default::default()
    };
    let mut out = String::with_capacity(bundle_mjs.len());
    let bundle = Bundle::new(bundle_mjs);
    let (mut i, mut byte_off) = (0, 0);
    let raw_fail = |origin, f: &exact_js_admit::Finding, base: usize| {
        let l = base + f.line.max(1);
        let mut loc = locs.get(l.saturating_sub(1)).cloned().flatten();
        if let Some(src) = &mut loc {
            if let Some((path, _)) = mounts.resolve(&src.file) {
                src.file = path;
            }
        }
        let where_str = match &loc {
            Some(src) => format!(
                "{}:{}:{} (bundle line {l})",
                src.file.display(),
                src.line,
                src.col
            ),
            None => format!("bundle line {l}"),
        };
        let helper = if base == 0 && loc.is_none() {
            let end = lines
                .iter()
                .zip(&locs)
                .take_while(|(_, loc)| loc.is_none())
                .map(|(line, _)| line.len())
                .sum::<usize>();
            generated_helper(&bundle_mjs[..end], f.byte_start)
        } else {
            None
        };
        let tag = helper.as_deref().unwrap_or(match origin {
            ModuleOrigin::NodeModules => "node_modules",
            ModuleOrigin::AppAuthored => "app",
        });
        let hint = if f.symbol == "[<dynamic>]" && helper.is_none() {
            "; use `switch`/`if` or `Map.get(...)` instead of dynamic object key indexing (`obj[key]`), or `.at(i)` for array lookup"
        } else {
            ""
        };
        let msg = format!(
            "JS admission refused `{}` in {tag} at {where_str}: {}{hint}",
            f.symbol, f.reason
        );
        let mut err = BuildError::new("contract-ts-admission", msg);
        err.location = loc;
        err
    };
    while i < lines.len() {
        let (origin, start_line, start_byte) = (origins[i], i, byte_off);
        while i < lines.len() && origins[i] == origin {
            byte_off += lines[i].len();
            i += 1;
        }
        counts.admit_segments += 1;
        counts.admit_bytes += byte_off - start_byte;
        let (admitted, _) = bundle
            .admit_segment(start_byte..byte_off, origin, grants)
            .map_err(|rep| raw_fail(origin, &rep.findings[0], start_line))?;
        out.push_str(&admitted);
    }
    counts.prelude_bytes = out.len();
    check_forbidden_globals(&out)
        .map_err(|f| BuildError::new("contract-ts-admission", format!("bundle refused: {f}")))?;
    counts.intl_bytes = out.len();
    let uses_intl = detect_uses_intl(&out);
    Ok((out, uses_intl, counts))
}

fn is_intl_member_method(name: &str) -> bool {
    matches!(
        name,
        "localeCompare"
            | "toLocaleString"
            | "toLocaleDateString"
            | "toLocaleTimeString"
            | "toLocaleLowerCase"
            | "toLocaleUpperCase"
            | "formatToParts"
            | "formatRangeToParts"
    )
}

struct IntlVisitor {
    found: bool,
}

impl<'a> Visit<'a> for IntlVisitor {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if it.name == "Intl" {
            self.found = true;
        }
    }

    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        if self.found {
            return;
        }
        let prop = it.property.name.as_str();
        if is_intl_member_method(prop)
            || (prop == "Intl"
                && matches!(
                    it.object.get_inner_expression(),
                    Expression::Identifier(id) if id.name == "globalThis"
                ))
        {
            self.found = true;
            return;
        }
        oxc_ast_visit::walk::walk_static_member_expression(self, it);
    }

    fn visit_computed_member_expression(&mut self, it: &ComputedMemberExpression<'a>) {
        if self.found {
            return;
        }
        if let Expression::StringLiteral(lit) = it.expression.get_inner_expression() {
            if let Some(prop) = lit.value.as_str() {
                if is_intl_member_method(prop)
                    || (prop == "Intl"
                        && matches!(
                            it.object.get_inner_expression(),
                            Expression::Identifier(id) if id.name == "globalThis"
                        ))
                {
                    self.found = true;
                    return;
                }
            }
        }
        oxc_ast_visit::walk::walk_computed_member_expression(self, it);
    }
}

fn detect_uses_intl(src: &str) -> bool {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
    let mut visitor = IntlVisitor { found: false };
    visitor.visit_program(&parsed.program);
    visitor.found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportClause {
    pub range: Range<usize>,
    /// (Exported name, local binding), in clause order.
    pub bindings: Vec<(String, String)>,
}

/// Admitted module bytes and their structurally verified export clause.
///
/// ```compile_fail
/// use exact_js_ts_build::BundleSource;
/// let _ = BundleSource::verify(String::new(), None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSource {
    text: String,
    export: Option<ExportClause>,
}

impl BundleSource {
    /// Verify the byte range accompanying a formatted bundle before lowering it.
    fn verify(text: String, range: Option<Range<usize>>) -> Result<Self, BuildError> {
        let export = read_export(&text)?;
        if export.as_ref().map(|clause| &clause.range) != range.as_ref() {
            return Err(export_range_error());
        }
        if let Some(clause) = &export {
            let slice = &text[clause.range.clone()];
            let parsed = read_export(slice)?;
            if !parsed.is_some_and(|parsed| {
                parsed.range == (0..slice.len()) && parsed.bindings == clause.bindings
            }) {
                return Err(export_range_error());
            }
        }
        Ok(Self { text, export })
    }

    pub fn export(&self) -> Option<&ExportClause> {
        self.export.as_ref()
    }
}

impl std::ops::Deref for BundleSource {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

fn export_range_error() -> BuildError {
    crate::bundle_error("export range must name the parsed export clause; rebuild app.ts")
}

fn describe_export(export: &ExportNamedDeclaration<'_>) -> ExportClause {
    ExportClause {
        range: export.span.start as usize..export.span.end as usize,
        bindings: export
            .specifiers
            .iter()
            .map(|spec| (spec.exported.name().into(), spec.local.name().into()))
            .collect(),
    }
}

fn read_export(bundle: &str) -> Result<Option<ExportClause>, BuildError> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, bundle, SourceType::mjs()).parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(crate::bundle_error(format!(
            "invalid admitted module: {}",
            error.message
        )));
    }
    let mut exports = parsed.program.body.iter().filter_map(|stmt| match stmt {
        Statement::ExportNamedDeclaration(export) => Some(export.as_ref()),
        _ => None,
    });
    let export = exports.next();
    if exports.next().is_some() {
        return Err(export_range_error());
    }
    Ok(export.map(describe_export))
}

fn format_exports(mut bundle: String) -> Result<BundleSource, BuildError> {
    let range = read_export(&bundle)?.map(|export| {
        let clause = bundle[export.range.clone()]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let start = export.range.start;
        bundle.replace_range(export.range, &clause);
        start..start + clause.len()
    });
    BundleSource::verify(bundle, range)
}

pub(crate) fn admit_and_format(
    raw: &str,
    map: &str,
    inputs: &[&str],
    grants: GrantedCapabilities,
    mounts: &crate::snapshot::SourceMounts,
) -> Result<(BundleSource, bool, AdmitCounts), BuildError> {
    let (bundle, intl, counts) = admit(raw, map, inputs, grants, mounts)?;
    Ok((format_exports(bundle)?, intl, counts))
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
