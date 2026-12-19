//! One pass over a reply body that keeps only what the destination type selects.
//!
//! Every byte is read once. Values outside the pointer and the type's fields are
//! validated and dropped as they are read, so retained memory is the projection, one
//! number lexeme and a frame per open container. Each number lexeme is converted once,
//! by the parser the current engine uses, so ranges and rounding agree; a document
//! that parser refuses anywhere, selected or not, is refused here. A reply bound to a
//! collection hands each selected number over as its lexeme instead ([`bound`]).
//!
//! A reply is decoded against the value its target holds: a string, record or list the
//! reply leaves equal, in the evaluator's sign-preserving sense, is the held one, so an
//! unchanged row of a list reply allocates nothing that outlives its decoding and a
//! later comparison of it with the held row is one pointer comparison.
use exact_core::CoreFault::{self, DepthBudgetExceeded, MalformedRecord as Bad};
use exact_core_http::Tokens;
use exact_js_value::Shape;
use exact_plan::Value;

/// Containers the current engine's parser opens before it refuses a document.
const DEPTH: usize = exact_plan::collection::FIELD_POINTER_DEPTH;

/// Work one decode did, counted in development builds.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub bytes: u64,
    pub numbers: u64,
    pub values: u64,
    /// Strings, records and lists built anew: what the reply changed against the held.
    pub built: u64,
    /// String bytes and list elements written into a new value: what was built anew holds,
    /// and nothing an equal value reads.
    pub copied: u64,
    /// Number lexemes converted to `f64`, counted in this crate's tests.
    #[cfg(test)]
    pub converted: u64,
    #[cfg(all(test, debug_assertions))]
    pub link_fields: usize,
    #[cfg(all(test, debug_assertions))]
    pub link_bytes: usize,
    /// Kind inspections made to explain a refused flat reply.
    #[cfg(debug_assertions)]
    pub kind_inspections: usize,
}

pub(crate) struct Selection<'a> {
    pub pointer: &'a [String],
    pub shape: &'a Shape,
    pub errors: bool,
    /// The value the target holds at the pointer.
    pub held: Option<&'a Value>,
    /// Seeds a second traversal inside the decode, which the byte law refuses.
    #[cfg(test)]
    pub repeat: bool,
}

pub(crate) struct Reader<'b, P> {
    pub(crate) json: Tokens<core::iter::Copied<core::slice::Iter<'b, u8>>>,
    limit: usize,
    lexeme: String,
    text: String,
    pub(crate) numbers: P,
    wrong_kind: u8,
    wrong_field: Option<(usize, &'static str, u8)>,
    failed_row: Option<MappedFieldFailure>,
    shifted: bool,
    #[cfg(debug_assertions)]
    counts: Counts,
}

/// What a selected place held: its value, a kind or shape the type refuses, or nothing.
type Got = Option<Value>;

/// The selected value, `None` when the body is not a document, the pointer finds
/// nothing, the type refuses what it finds, or a GraphQL reply reports errors.
pub(crate) fn select<P: Numbers + Default>(
    body: &[u8],
    selection: &Selection<'_>,
) -> (Option<Value>, Counts) {
    select_with(body, selection, P::default())
}

pub(crate) fn select_listed<P: Numbers + Default>(
    body: &[u8],
    selection: &Selection<'_>,
) -> (Option<Value>, bool) {
    let mut shifted = false;
    let (value, _) = select_with_failure(
        body,
        selection,
        P::default(),
        &mut None,
        Some(&mut shifted),
        Whole,
    );
    (value, shifted)
}

pub(crate) fn select_with<P: Numbers>(
    body: &[u8],
    selection: &Selection<'_>,
    policy: P,
) -> (Option<Value>, Counts) {
    select_with_failure(body, selection, policy, &mut None, None, Whole)
}

pub(crate) fn select_with_by<P: Numbers>(
    body: &[u8],
    selection: &Selection<'_>,
    policy: P,
    doc: impl Document,
) -> (Option<Value>, Counts) {
    select_with_failure(body, selection, policy, &mut None, None, doc)
}

pub(crate) fn select_spelled(
    body: &[u8],
    selection: &Selection<'_>,
    failure: &mut Option<MappedFieldFailure>,
) -> (Option<Value>, Counts) {
    select_spelled_by(body, selection, failure, Whole)
}

pub(crate) fn select_spelled_by(
    body: &[u8],
    selection: &Selection<'_>,
    failure: &mut Option<MappedFieldFailure>,
    doc: impl Document,
) -> (Option<Value>, Counts) {
    select_with_failure(body, selection, Spelled, failure, None, doc)
}

/// How one traversal reads the document: whole, as every decode does, or, for a paged
/// reply alone, with the next page's cursor read in the same pass.
pub(crate) trait Document: Copy {
    fn read<P: Numbers>(
        self,
        reader: &mut Reader<'_, P>,
        selection: &Selection<'_>,
    ) -> Result<Option<Value>, CoreFault>;
}

/// The document read whole.
#[derive(Clone, Copy)]
pub(crate) struct Whole;

impl Document for Whole {
    #[inline(always)]
    fn read<P: Numbers>(
        self,
        reader: &mut Reader<'_, P>,
        selection: &Selection<'_>,
    ) -> Result<Option<Value>, CoreFault> {
        reader.document(selection)
    }
}

fn select_with_failure<P: Numbers>(
    body: &[u8],
    selection: &Selection<'_>,
    policy: P,
    failure: &mut Option<MappedFieldFailure>,
    mut shifted_out: Option<&mut bool>,
    doc: impl Document,
) -> (Option<Value>, Counts) {
    let mut counts = Counts::default();
    // A root that is both projected and checked for errors is read twice.
    let twice = selection.errors && selection.pointer.first().is_none_or(|t| t == "errors");
    let result = if twice {
        let projected = read(body, &mut counts, policy, |reader| {
            let result = doc.read(
                reader,
                &Selection {
                    pointer: selection.pointer,
                    shape: selection.shape,
                    errors: false,
                    held: selection.held,
                    #[cfg(test)]
                    repeat: false,
                },
            );
            if P::FLAT_FAILURE {
                *failure = reader.failed_row;
            }
            if let Some(s) = shifted_out.as_deref_mut() {
                *s |= reader.shifted;
            }
            result
        });
        let errors = read(body, &mut counts, P::Errors::default(), |reader| {
            reader.errors_only()
        });
        projected.map(|value| value.filter(|_| errors == Ok(false)))
    } else {
        read(body, &mut counts, policy, |reader| {
            let result = doc.read(reader, selection);
            if P::FLAT_FAILURE {
                *failure = reader.failed_row;
            }
            if let Some(s) = shifted_out.as_deref_mut() {
                *s |= reader.shifted;
            }
            result
        })
    };
    #[cfg(test)]
    let result = if selection.repeat {
        read(body, &mut counts, policy, |reader| {
            doc.read(reader, selection)
        })
        .and(result)
    } else {
        result
    };
    (result.ok().flatten(), counts)
}

/// One traversal of the body, its work added to `counts` in development builds.
fn read<P: Numbers, T>(
    body: &[u8],
    counts: &mut Counts,
    policy: P,
    f: impl FnOnce(&mut Reader<'_, P>) -> T,
) -> T {
    let mut reader = Reader::new(body, policy);
    let result = f(&mut reader);
    #[cfg(debug_assertions)]
    {
        counts.bytes += reader.json.bytes;
        counts.numbers += reader.counts.numbers;
        counts.values += reader.counts.values;
        counts.built += reader.counts.built;
        counts.copied += reader.counts.copied;
        counts.kind_inspections += reader.counts.kind_inspections;
        #[cfg(test)]
        {
            counts.converted += reader.counts.converted;
        }
    }
    let _ = counts;
    result
}

impl<'b, P: Numbers> Reader<'b, P> {
    fn new(body: &'b [u8], numbers: P) -> Self {
        let limit = body.len().saturating_add(1);
        Reader {
            json: Tokens::new(body.iter().copied(), limit),
            limit,
            lexeme: String::new(),
            text: String::new(),
            numbers,
            wrong_kind: 0,
            wrong_field: None,
            failed_row: None,
            shifted: false,
            #[cfg(debug_assertions)]
            counts: Counts::default(),
        }
    }

    fn document(&mut self, selection: &Selection<'_>) -> Result<Option<Value>, CoreFault> {
        let (value, errors) = self.root(selection)?;
        self.end()?;
        Ok(value.filter(|_| !errors))
    }

    /// The root also answers whether a GraphQL reply carries a nonempty `errors` array,
    /// when its pointer begins with another member.
    fn root(&mut self, selection: &Selection<'_>) -> Result<(Got, bool), CoreFault> {
        if !selection.errors {
            return Ok((self.pointer(selection, 0, 0)?, false));
        }
        self.json.space();
        if self.json.peek() != Some(b'{') {
            self.skip(0)?;
            return Ok((None, false));
        }
        self.open(0)?;
        let names = [selection.pointer[0].as_str(), "errors"];
        let (mut value, mut errors) = (None, false);
        self.members(
            |reader, index| match index {
                Some(0) => {
                    value = reader.pointer(selection, 1, 1)?;
                    Ok(())
                }
                Some(_) => {
                    errors = reader.nonempty_array(1)?;
                    Ok(())
                }
                None => reader.skip(1),
            },
            &names,
        )?;
        Ok((value, errors))
    }

    /// Whether the root is an object whose last `errors` member is a nonempty array.
    fn errors_only(&mut self) -> Result<bool, CoreFault> {
        self.json.space();
        if self.json.peek() != Some(b'{') {
            self.skip(0)?;
        } else {
            self.open(0)?;
            let mut errors = false;
            self.members(
                |reader, index| match index {
                    Some(_) => {
                        errors = reader.nonempty_array(1)?;
                        Ok(())
                    }
                    None => reader.skip(1),
                },
                &["errors"],
            )?;
            self.end()?;
            return Ok(errors);
        }
        self.end()?;
        Ok(false)
    }

    fn end(&mut self) -> Result<(), CoreFault> {
        self.json.space();
        if self.json.peek().is_some() {
            return Err(Bad);
        }
        Ok(())
    }

    /// Descend the pointer from token `level`, then project the shape.
    fn pointer(
        &mut self,
        selection: &Selection<'_>,
        level: usize,
        depth: usize,
    ) -> Result<Got, CoreFault> {
        if P::FLAT_FAILURE {
            self.wrong_field = None;
            self.failed_row = None;
        }
        let Some(token) = selection.pointer.get(level) else {
            return P::leaf(self, selection, depth);
        };
        let mut found = None;
        self.children([token.as_str()], depth, |reader, _| {
            found = reader.pointer(selection, level + 1, depth + 1)?;
            Ok(())
        })?;
        Ok(found)
    }

    fn children<const N: usize>(
        &mut self,
        names: [&str; N],
        depth: usize,
        mut matched: impl FnMut(&mut Self, usize) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        self.json.space();
        let mut visit = |reader: &mut Self, index| match index {
            Some(index) => matched(reader, index),
            None => reader.skip(depth + 1),
        };
        match self.json.peek().ok_or(Bad)? {
            b'{' => {
                self.open(depth)?;
                self.members(visit, &names)
            }
            b'[' => {
                self.open(depth)?;
                let indices = names.map(array_index);
                self.elements(|reader, i| {
                    visit(reader, indices.iter().position(|&at| at == Some(i)))
                })
            }
            _ => self.skip(depth),
        }
    }

    #[inline(always)]
    fn child(
        &mut self,
        slot: usize,
        shape: &Shape,
        depth: usize,
        held: Option<&Value>,
    ) -> Result<Got, CoreFault> {
        let parent = self.numbers;
        self.numbers = parent.child(slot);
        let value = self.project(shape, depth, held);
        self.numbers = parent;
        value
    }

    /// The value at the cursor as `shape` selects it, as the current engine projects it;
    /// where it is identical to `held`, `held` itself.
    pub(crate) fn project(
        &mut self,
        shape: &Shape,
        depth: usize,
        held: Option<&Value>,
    ) -> Result<Got, CoreFault> {
        self.json.space();
        let next = self.json.peek().ok_or(Bad)?;
        if let (Shape::Option(inner), false) = (shape, next == b'n') {
            let kept = match held {
                Some(Value::Option(Some(v))) => Some(&**v),
                _ => None,
            };
            let value = self.child(0, inner, depth, kept)?;
            return Ok(match (value, held) {
                (Some(v), Some(h @ Value::Option(Some(k)))) if identical(&v, k) => Some(h.clone()),
                (v, _) => v.map(Value::some),
            });
        }
        let value = match (shape, next) {
            (_, b'n') => {
                self.json.literal(b"null")?;
                match shape {
                    Shape::Option(_) => Some(Value::NONE),
                    Shape::Unit => Some(Value::Unit),
                    _ => None,
                }
            }
            (_, b't' | b'f') => {
                let truth = next == b't';
                self.json.literal(if truth { b"true" } else { b"false" })?;
                matches!(shape, Shape::Bool).then_some(Value::Bool(truth))
            }
            (Shape::String, b'"') => match self.text(held.and_then(Value::as_str))? {
                false => held.cloned(),
                true => {
                    let v = Value::str(&self.text);
                    Some(self.built(v))
                }
            },
            (_, b'"') => {
                self.json.string(|_| Ok(()))?;
                None
            }
            (_, b'-' | b'0'..=b'9') => P::number(self, shape)?,
            (Shape::List(inner), b'[') => {
                self.open(depth)?;
                let kept = match held {
                    Some(Value::List(items)) => &items[..],
                    _ => &[],
                };
                // While every element is the held one at its place, nothing is copied: the
                // list is built from the first element that differs, with the held prefix.
                // On an insertion, removal or move, resync the held cursor so surviving
                // elements share their held allocations instead of rebuilding the tail.
                let (mut list, mut count, mut failed) = (None::<Vec<Value>>, 0, false);
                let mut copied = 0;
                let mut cursor = 0usize;
                let mut shifted = false;
                let mut leading = true;
                let mut skipped: Vec<usize> = Vec::new();
                self.elements(|reader, i| {
                    if failed {
                        return reader.skip(depth + 1);
                    }
                    reader.numbers.element(i)?;
                    let Some(mut v) = reader.child(0, inner, depth + 1, kept.get(cursor))? else {
                        failed = true;
                        if P::FLAT_FAILURE {
                            let (slot, expected, actual) = reader.wrong_field.take().map_or(
                                (None, "object", reader.wrong_kind),
                                |(slot, expected, actual)| (Some(slot), expected, actual),
                            );
                            reader.failed_row = Some(MappedFieldFailure {
                                row: i,
                                slot,
                                expected,
                                actual: json_kind(actual),
                            });
                            #[cfg(debug_assertions)]
                            {
                                reader.counts.kind_inspections += 1;
                            }
                        }
                        return Ok(());
                    };
                    count = i + 1;
                    if kept.get(cursor).is_some_and(|k| identical(&v, k)) {
                        leading = false;
                        cursor += 1;
                        if !shifted && list.is_none() {
                            return Ok(());
                        }
                    } else if !kept.is_empty() {
                        if kept.get(cursor + 1).is_some_and(|k| deep_identical(&v, k)) {
                            if skipped.len() < 16 {
                                skipped.push(cursor);
                            }
                            v = kept[cursor + 1].clone();
                            cursor += 2;
                            shifted = true;
                        } else if cursor > 0 && deep_identical(&v, &kept[cursor - 1]) {
                            v = kept[cursor - 1].clone();
                            shifted = true;
                        } else if leading && !shifted && cursor > 1 && deep_identical(&v, &kept[0])
                        {
                            v = kept[0].clone();
                            cursor = 1;
                            shifted = true;
                        } else if let Some(pos) =
                            skipped.iter().position(|&s| deep_identical(&v, &kept[s]))
                        {
                            let old = skipped.swap_remove(pos);
                            v = kept[old].clone();
                            shifted = true;
                        } else if i == 0
                            && kept.len() > 1
                            && deep_identical(&v, &kept[kept.len() - 1])
                        {
                            v = kept[kept.len() - 1].clone();
                            shifted = true;
                        } else if cursor < kept.len() {
                            cursor += 1;
                        }
                    }
                    let list = match &mut list {
                        Some(list) => list,
                        None => {
                            let mut prefix = Vec::new();
                            prefix.try_reserve(i + 1)?;
                            prefix.extend(kept[..i].iter().cloned());
                            copied += i as u64;
                            list.insert(prefix)
                        }
                    };
                    list.try_reserve(1)?;
                    list.push(v);
                    copied += 1;
                    Ok(())
                })?;
                #[cfg(debug_assertions)]
                {
                    self.counts.copied += copied;
                }
                let _ = copied;
                if shifted {
                    self.shifted = true;
                }
                let is_list = matches!(held, Some(Value::List(_)));
                match (failed, list) {
                    (true, _) => None,
                    (false, Some(list)) => Some(self.built(Value::list(list))),
                    (false, None) if is_list && count == kept.len() => held.cloned(),
                    (false, None) => {
                        let mut prefix = Vec::new();
                        prefix.try_reserve(count)?;
                        prefix.extend(kept[..count].iter().cloned());
                        #[cfg(debug_assertions)]
                        {
                            self.counts.copied += count as u64;
                        }
                        Some(self.built(Value::list(prefix)))
                    }
                }
            }
            (Shape::Record(fields), b'{') => {
                self.open(depth)?;
                // An absent optional field still occupies one slot in the record.
                self.numbers.charge(fields.len(), 0)?;
                // A record of up to sixteen fields reads its names and values in place.
                let mut names: Vec<&str> = Vec::new();
                let mut short = [""; 16];
                let names: &[&str] = if fields.len() <= short.len() {
                    for (slot, (name, _)) in short.iter_mut().zip(fields) {
                        *slot = name.as_str();
                    }
                    &short[..fields.len()]
                } else {
                    names.extend(fields.iter().map(|(name, _)| name.as_str()));
                    &names
                };
                let kept = match held {
                    Some(Value::Record(items)) if items.len() == fields.len() => Some(&items[..]),
                    _ => None,
                };
                // Keep the mismatch only for a member the shape did not accept.
                type Found = Option<Result<Value, u8>>;
                let mut wide: Vec<Found> = Vec::new();
                let mut slots: [Found; 16] = Default::default();
                let found: &mut [Found] = if fields.len() <= slots.len() {
                    &mut slots[..fields.len()]
                } else {
                    wide.resize(fields.len(), None);
                    &mut wide
                };
                self.members(
                    |reader, index| match index {
                        Some(i) => {
                            let k = kept.and_then(|k| k.get(i));
                            let v = reader.child(i, &fields[i].1, depth + 1, k)?;
                            found[i] = Some(v.ok_or_else(|| reader.wrong_kind));
                            Ok(())
                        }
                        None => reader.skip(depth + 1),
                    },
                    names,
                )?;
                // Only a held record of these fields is kept, the empty record included.
                let same = kept.is_some_and(|kept| {
                    (found.iter().zip(fields).zip(kept)).all(|((f, (_, shape)), k)| {
                        match (f, shape) {
                            (Some(Ok(v)), _) => identical(v, k),
                            (None, Shape::Option(_)) => identical(&Value::NONE, k),
                            _ => false,
                        }
                    })
                });
                if same {
                    held.cloned()
                } else {
                    let mut values = Vec::new();
                    values.try_reserve(fields.len())?;
                    for (found, (_, shape)) in found.iter_mut().zip(fields) {
                        match (found.take(), shape) {
                            (Some(Ok(v)), _) => values.push(v),
                            (None, Shape::Option(_)) => values.push(Value::NONE),
                            (value, shape) => {
                                if P::FLAT_FAILURE {
                                    let slot = values.len();
                                    let kind = value.and_then(Result::err).unwrap_or(0);
                                    self.wrong_field = Some((slot, scalar_kind(shape), kind));
                                }
                                return Ok(None);
                            }
                        }
                    }
                    Some(self.built(Value::record(values)))
                }
            }
            _ => {
                self.skip(depth)?;
                None
            }
        };
        if P::FLAT_FAILURE && value.is_none() {
            self.wrong_kind = next;
        }
        #[cfg(debug_assertions)]
        {
            self.counts.values += u64::from(value.is_some());
        }
        Ok(value)
    }

    /// Compare each part to the held string. On a difference, copy the matching
    /// prefix and the remaining text to `self.text` and return true.
    fn text(&mut self, held: Option<&str>) -> Result<bool, CoreFault> {
        let limit = self.limit;
        let (mut len, mut differed) = (0usize, false);
        self.text.clear();
        self.json.string(|part| {
            self.numbers.charge(0, part.len())?;
            if part.len() > limit - len {
                return Err(Bad);
            }
            let same = held.and_then(|h| h.as_bytes().get(len..len + part.len()));
            if !differed && same == Some(part.as_bytes()) {
                len += part.len();
                return Ok(());
            }
            if !differed {
                self.text.try_reserve(len + part.len())?;
                self.text
                    .push_str(held.and_then(|h| h.get(..len)).unwrap_or_default());
                differed = true;
            }
            self.text.try_reserve(part.len())?;
            self.text.push_str(part);
            len += part.len();
            Ok(())
        })?;
        if !differed {
            if held.is_some_and(|h| h.len() == len) {
                return Ok(false);
            }
            if let Some(prefix) = held.and_then(|h| h.get(..len)) {
                self.text.try_reserve(prefix.len())?;
                self.text.push_str(prefix);
            }
        }
        #[cfg(debug_assertions)]
        {
            self.counts.copied += self.text.len() as u64;
        }
        Ok(true)
    }

    /// A value the reply built anew, counted.
    pub(crate) fn built(&mut self, v: Value) -> Value {
        #[cfg(debug_assertions)]
        {
            self.counts.built += 1;
        }
        v
    }

    pub(crate) fn open(&mut self, depth: usize) -> Result<(), CoreFault> {
        if depth >= DEPTH {
            return Err(DepthBudgetExceeded);
        }
        self.json.next().map(drop)
    }

    /// Each member of an open object; `index` names which of `names` its key is.
    pub(crate) fn members(
        &mut self,
        mut member: impl FnMut(&mut Self, Option<usize>) -> Result<(), CoreFault>,
        names: &[&str],
    ) -> Result<(), CoreFault> {
        let longest = names.iter().map(|n| n.len()).max().unwrap_or(0);
        if self.json.take(b'}') {
            return Ok(());
        }
        loop {
            let index = self.json.name(names, longest)?;
            self.json.expect(b':')?;
            member(self, index)?;
            if self.json.take(b'}') {
                return Ok(());
            }
            self.json.expect(b',')?;
        }
    }

    pub(crate) fn elements(
        &mut self,
        mut element: impl FnMut(&mut Self, usize) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        if self.json.take(b']') {
            return Ok(());
        }
        for i in 0.. {
            element(self, i)?;
            if self.json.take(b']') {
                break;
            }
            self.json.expect(b',')?;
        }
        Ok(())
    }

    fn nonempty_array(&mut self, depth: usize) -> Result<bool, CoreFault> {
        self.json.space();
        if self.json.peek() != Some(b'[') {
            self.skip(depth)?;
            return Ok(false);
        }
        self.open(depth)?;
        let mut any = false;
        self.elements(|reader, _| {
            any = true;
            reader.skip(depth + 1)
        })?;
        Ok(any)
    }

    /// Validate and drop one value.
    pub(crate) fn skip(&mut self, depth: usize) -> Result<(), CoreFault> {
        self.json.space();
        match self.json.peek().ok_or(Bad)? {
            b'"' => self.json.string(|_| Ok(())),
            b'n' => self.json.literal(b"null"),
            b't' => self.json.literal(b"true"),
            b'f' => self.json.literal(b"false"),
            b'-' | b'0'..=b'9' => P::ignored(self),
            b'[' => {
                self.open(depth)?;
                self.elements(|reader, _| reader.skip(depth + 1))
            }
            b'{' => {
                self.open(depth)?;
                self.members(|reader, _| reader.skip(depth + 1), &[])
            }
            _ => Err(Bad),
        }
    }

    /// One number lexeme, converted once by the current engine's parser.
    fn number(&mut self) -> Result<f64, CoreFault> {
        bound::lexeme!(self);
        #[cfg(all(test, debug_assertions))]
        {
            self.counts.converted += 1;
        }
        // A plain integer of at most 15 digits is exact in binary64, as the parser gives it;
        // a negative zero and every other lexeme go to the parser.
        let digits = self.lexeme.strip_prefix('-').unwrap_or(&self.lexeme);
        if digits.len() <= 15 && digits.bytes().all(|b| b.is_ascii_digit()) && digits != "0" {
            let n = digits
                .bytes()
                .fold(0u64, |n, b| n * 10 + u64::from(b - b'0')) as f64;
            return Ok(if digits.len() < self.lexeme.len() {
                -n
            } else {
                n
            });
        }
        let number: serde_json::Number = self.lexeme.parse().map_err(|_| Bad)?;
        number.as_f64().ok_or(Bad)
    }

    fn push(&mut self) -> Result<(), CoreFault> {
        self.lexeme.try_reserve(1)?;
        self.lexeme.push(char::from(self.json.next()?));
        Ok(())
    }

    fn digits(&mut self) -> Result<(), CoreFault> {
        if !self.json.peek().is_some_and(|b| b.is_ascii_digit()) {
            return Err(Bad);
        }
        while self.json.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.push()?;
        }
        Ok(())
    }
}

/// Whether `a` is `b` as the evaluator's sign-preserving equivalence sees it, read without
/// descending: one allocation for a string, record or list, equal bits for a number.
pub(crate) fn identical(a: &Value, b: &Value) -> bool {
    #[cfg(test)]
    crate::listed::tests::compared();
    match (a, b) {
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => {
            exact_plan::Items::ptr_eq(a, b)
        }
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Unit, Value::Unit) => true,
        (Value::Option(None), Value::Option(None)) => true,
        (Value::Option(Some(a)), Value::Option(Some(b))) => std::rc::Rc::ptr_eq(a, b),
        _ => Value::same_str(a, b),
    }
}

/// Sign-preserving structural equality used to resync a shifted list element to a held
/// allocation during one-pass decoding.
fn deep_identical(a: &Value, b: &Value) -> bool {
    if identical(a, b) {
        return true;
    }
    match (a, b) {
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| deep_identical(x, y))
        }
        (Value::Option(Some(a)), Value::Option(Some(b))) => deep_identical(a, b),
        _ => a.as_str().is_some() && a.as_str() == b.as_str(),
    }
}

pub(super) use exact_js_value::declared::array_index;

fn scalar_kind(shape: &Shape) -> &'static str {
    let scalar = match shape {
        Shape::Option(inner) => inner,
        shape => shape,
    };
    match scalar {
        Shape::Bool => "boolean",
        Shape::Number => "number",
        Shape::String => "string",
        _ => "declared type",
    }
}

fn json_kind(byte: u8) -> &'static str {
    match byte {
        0 => "missing",
        b'n' => "null",
        b't' | b'f' => "boolean",
        b'"' => "string",
        b'[' => "array",
        b'{' => "object",
        _ => "number",
    }
}

mod bound;
pub use bound::MappedFieldFailure;
pub(crate) use bound::{conforms_spelled, select_mapped, Converted, Limit, Numbers, Page, Spelled};

#[cfg(all(test, debug_assertions))]
mod tests;

pub(crate) mod paged;
#[cfg(test)]
mod paged_tests;
