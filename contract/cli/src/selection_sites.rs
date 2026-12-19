//! Compile-time declaration decisions share the plan-bound development envelope.
use super::SourceMap;
use contract_lower::{AttributeArms, CaptureSites, Profile};
use contract_syntax::Span;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

pub(super) type LineStarts = HashMap<u32, Vec<usize>>;

impl SourceMap {
    /// Compile with an explicit source-site request.
    pub fn compile_path_capturing(
        path: &std::path::Path,
        capture: CaptureSites,
    ) -> Result<(exact_plan::Plan, Option<SourceMap>), crate::CompileError> {
        Self::compile_path_source_capturing(path, &crate::read_source(path)?, capture)
    }

    /// Compile the observed source snapshot with an explicit source-site request.
    pub fn compile_path_source_capturing(
        path: &std::path::Path,
        source: &str,
        capture: CaptureSites,
    ) -> Result<(exact_plan::Plan, Option<SourceMap>), crate::CompileError> {
        crate::compile_path_warned(path, source, capture, true, Profile::Web, None)
            .map_err(crate::first)
    }

    /// Forma declarations extend to the end of their line, excluding CRLF.
    pub(super) fn declaration_range(
        &self,
        source: usize,
        line: u32,
        col: u32,
        lines: &mut LineStarts,
    ) -> Result<Value, String> {
        let first = Span::at(line, 1, 1, source as u32);
        let [at, _] = self.source_range(first, first, lines)?;
        let text = self.sources.texts[source][at as usize..]
            .lines()
            .next()
            .ok_or("missing declaration line")?;
        self.selection_range(
            Span::at(line, col, text.len() as u32 + 1, source as u32),
            lines,
        )
    }

    pub(super) fn selection_range(
        &self,
        span: Span,
        lines: &mut LineStarts,
    ) -> Result<Value, String> {
        let end = self.sites.extents.get(&span).copied().unwrap_or(span);
        self.selection_token_range(span, end, lines)
    }

    fn selection_token_range(
        &self,
        span: Span,
        end: Span,
        lines: &mut LineStarts,
    ) -> Result<Value, String> {
        let path = self
            .sources
            .home(span.source_id as usize)
            .filter(|p| super::public_path(p))
            .ok_or("selection source needs a public identity")?;
        let [start, stop] = self.source_range(span, end, lines)?;
        Ok(
            json!({"file":path,"start":start,"end":stop,"line":span.line,"col":span.col,"end_line":end.line,"end_col":end.end_col}),
        )
    }
    pub(super) fn selection_sites(&self, bytes: &[u8]) -> Result<Value, String> {
        let plan = exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?;
        let mut lines = LineStarts::new();
        let tokens = self.token_selections(&plan, &mut lines)?;
        let omitted = self.omitted_sites(&mut lines)?;
        let mut rows = serde_json::Map::new();
        for s in &self.sites.selections {
            let candidates = s
                .candidates
                .iter()
                .map(|s| self.selection_range(*s, &mut lines))
                .collect::<Result<Vec<_>, _>>()?;
            let inputs = s
                .inputs
                .iter()
                .map(|(name, (first, last), code)| {
                    Ok(json!({
                        "name": name,
                        "range": self.selection_token_range(*first, *last, &mut lines)?,
                        "code": [code.offset, code.len],
                    }))
                })
                .collect::<Result<Vec<_>, String>>()?;
            rows.insert(s.key.to_string(),json!({"candidates":candidates,"winner":[s.winner.offset,s.winner.len],"guards":s.guards.iter().map(|c|[c.offset,c.len]).collect::<Vec<_>>(),"inputs":inputs}));
        }
        let legacy = !rows.is_empty()
            || tokens.as_object().is_some_and(|t| !t.is_empty())
            || omitted.as_object().is_some_and(|t| !t.is_empty());
        let mut attribute_rows = serde_json::Map::new();
        let mut arm_sources = BTreeSet::new();
        let mut code = String::with_capacity(2 * self.sites.arm_program.len());
        let base = self
            .sites
            .selection_program
            .as_ref()
            .unwrap_or(&plan)
            .code_len();
        for arm in &self.sites.attribute_arms {
            let source = arm.condition[0].source_id as usize;
            let offset = base + code.len() / 2;
            let Some(record) = self.attribute_arm(arm, offset, source, &mut lines)? else {
                continue;
            };
            let start = arm.winner.offset as usize;
            for byte in &self.sites.arm_program[start..start + arm.winner.len as usize] {
                write!(code, "{byte:02x}").expect("writing a String succeeds");
            }
            arm_sources.insert(source);
            attribute_rows.insert(arm.key.to_string(), json!({"arms": [record]}));
        }
        if !legacy && attribute_rows.is_empty() {
            return Ok(Value::Null);
        }
        let inputs: Vec<_> = if legacy {
            self.sources.digested().map(|(_, digest)| digest).collect()
        } else {
            arm_sources
                .into_iter()
                .map(|id| self.sources.digests[id].as_str())
                .collect()
        };
        let mut out = json!({"rows":rows,"tokens":tokens,"omitted":omitted,"inputs":inputs});
        if let Some(program) = &self.sites.selection_program {
            // Keep byte-vector codecs out of shared compiler instantiations (LLP 1172.020 E10).
            out["program"] = Value::Array(program.encode().into_iter().map(Value::from).collect());
        }
        if !attribute_rows.is_empty() {
            out["attribute_rows"] = Value::Object(attribute_rows);
            out["arm_program"] = json!({"code": code, "strings": []});
        }
        Ok(out)
    }

    fn attribute_arm(
        &self,
        arm: &AttributeArms,
        winner_offset: usize,
        source: usize,
        lines: &mut LineStarts,
    ) -> Result<Option<Value>, String> {
        let file = self
            .sources
            .home(source)
            .filter(|p| super::public_path(p))
            .ok_or("attribute arm source needs a public identity")?;
        let text = &self.sources.texts[source];
        let lines = lines.entry(arm.condition[0].source_id).or_insert_with(|| {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        });
        let offset = |span: Span, col: u32| {
            let line = *lines.get(span.line.checked_sub(1)? as usize)?;
            (span.source_id as usize == source).then_some(line + col.checked_sub(1)? as usize)
        };
        let range = |[first, last]: [Span; 2]| {
            let start = offset(first, first.col);
            let end = offset(last, last.end_col);
            start
                .zip(end)
                .and_then(|(start, end)| text.get(start..end).map(|_| [start, end]))
                .ok_or("invalid attribute arm range")
        };
        // Parentheses are erased by parsing. Check that a sign and its
        // digits have a contiguous literal range in the observed source.
        for [sign, number] in arm.leaves {
            if sign != number {
                let gap = offset(sign, sign.end_col)
                    .zip(offset(number, number.col))
                    .and_then(|(from, to)| text.get(from..to))
                    .ok_or("invalid signed number range")?;
                if !gap.chars().all(char::is_whitespace) {
                    return Ok(None);
                }
            }
        }
        let [yes, no] = arm.leaves;
        Ok(Some(json!({
            "declaration": 0,
            "attribute": arm.attribute,
            "file": file,
            "winner": [winner_offset, arm.winner.len],
            "leaves": [
                {"literal": true, "range": range(yes)?, "guard": 0},
                {"literal": true, "range": range(no)?, "guard": 1},
            ],
            "conditions": [{"literal": false, "range": range(arm.condition)?, "leaves": [0, 1]}],
        })))
    }
}

impl SourceMap {
    fn token_selections(
        &self,
        plan: &exact_plan::Plan,
        lines: &mut LineStarts,
    ) -> Result<Value, String> {
        let mut tokens = serde_json::Map::new();
        for (source, text) in self.sources.texts.iter().enumerate() {
            if !self
                .sources
                .home(source)
                .is_some_and(|p| p.ends_with(".forma"))
            {
                continue;
            }
            let design = exact_forma::parse(text).map_err(|e| format!("{e:?}"))?;
            if !design.tokens.iter().any(|t| !t.whens.is_empty()) {
                continue;
            }
            let folded = exact_forma::traced(|| {
                exact_forma::check_design(design.clone(), &contract_lower::forma_vocab())
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut range = |line, col| self.declaration_range(source, line, col, lines);
            for (id, p) in plan.theme.iter().enumerate() {
                let name = plan.str(p.name);
                let Some(index) = folded.tokens.iter().position(|t| t.name == name) else {
                    continue;
                };
                let Some(token) = design.tokens.iter().find(|t| t.name.value == name) else {
                    continue;
                };
                let mut candidates = vec![range(token.name.line, token.name.col)?];
                for w in &token.whens {
                    candidates.push(range(w.line, w.col)?)
                }
                let mut tuples = vec![];
                for tuple in 0..folded.tuples {
                    let mut sides = vec![];
                    for side in 0..2 {
                        let winner = folded.tokens[index].by_tuple.selected[tuple][side]
                            .map_or(0, |i| i + 1);
                        let mut links = vec![];
                        fn walk(
                            index: usize,
                            tuple: usize,
                            side: usize,
                            folded: &exact_forma::Folding,
                            range: &mut impl FnMut(u32, u32) -> Result<Value, String>,
                            seen: &mut Vec<usize>,
                            links: &mut Vec<Value>,
                        ) -> Result<(), String> {
                            if seen.contains(&index) {
                                return Ok(());
                            }
                            seen.push(index);
                            let checked = &folded.tokens[index];
                            let t = folded
                                .design
                                .tokens
                                .iter()
                                .find(|t| t.name.value == checked.name)
                                .ok_or("selected token has no declaration")?;
                            let which = checked.by_tuple.selected[tuple][side];
                            let (line, col, value) = match which {
                                Some(i) => {
                                    let w = &t.whens[i];
                                    (w.line, w.col, &w.value.value)
                                }
                                None => (t.name.line, t.name.col, &t.value.value),
                            };
                            links.push(range(line, col)?);
                            for word in
                                value.split(|c: char| !c.is_alphanumeric() && !"._-".contains(c))
                            {
                                if let Some(i) = folded.tokens.iter().position(|t| t.name == word) {
                                    walk(i, tuple, side, folded, range, seen, links)?
                                }
                            }
                            Ok(())
                        }
                        walk(
                            index,
                            tuple,
                            side,
                            &folded,
                            &mut range,
                            &mut vec![],
                            &mut links,
                        )?;
                        sides.push(json!({"winner":winner,"links":links}));
                    }
                    tuples.push(sides);
                }
                tokens.insert(
                    id.to_string(),
                    json!({"candidates":candidates,"tuples":tuples}),
                );
            }
        }
        Ok(Value::Object(tokens))
    }
}

impl SourceMap {
    /// Packed node and style keys in the declaration selection table.
    pub fn selection_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.sites.selections.iter().map(|row| row.key)
    }

    /// Extended development records are selected only by readers of declaration choices.
    pub fn selection_table(&self, plan: &[u8], app: &std::path::Path) -> Result<Vec<u8>, String> {
        use sha2::{Digest, Sha256};
        let mut out = self.development_table(plan, app)?;
        let selections = self.selection_sites(plan)?;
        if selections != Value::Null {
            out.truncate(out.len() - 32);
            let locations = out.split_off(36);
            out[3] = 2;
            out.extend_from_slice(&(locations.len() as u32).to_le_bytes());
            out.extend_from_slice(&locations);
            out.extend_from_slice(&serde_json::to_vec(&selections).map_err(|e| e.to_string())?);
            out.extend_from_slice(&Sha256::digest(&out));
        }
        Ok(out)
    }
}
