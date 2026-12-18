use exact_text_tables::{bidi_class, script, BidiClass, Script};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex, OnceLock, Weak,
    },
};
use windows::Win32::Graphics::DirectWrite::*;
use windows_core::{implement, ComObject, Interface, OutRef, Ref, Result, PCWSTR};

#[derive(Clone, PartialEq)]
struct Options {
    locale: Option<Box<[u16]>>,
    numbers: Option<IDWriteNumberSubstitution>,
    direction: DWRITE_READING_DIRECTION,
    collection: Option<IDWriteFontCollection>,
    family: Option<Box<[u16]>>,
    stretch: DWRITE_FONT_STRETCH,
}

// A Markdown span can change either value before the next font lookup.
#[derive(Eq, Hash, PartialEq)]
struct Lookup {
    text: Box<[u16]>,
    weight: i32,
    style: i32,
}

#[derive(Clone, Default)]
struct Mapping {
    length: u32,
    font: Option<IDWriteFont>,
    scale: f32,
}

#[derive(Default)]
struct Table {
    stop: Option<Arc<AtomicBool>>,
    reuse: bool,
    dense: bool,
    options: OnceLock<Options>,
    by_text: Mutex<HashMap<Lookup, Mapping>>,
}

const MIN_LOCAL_LOOKUP: usize = 512;
pub(super) const DENSE_PARAGRAPH: usize = 1024;

pub(super) fn bmp_picture(c: u16) -> bool {
    c >= 0xa9
        && char::from_u32(u32::from(c)).is_some_and(exact_text_tables::is_extended_pictographic)
}

fn han(c: u16) -> bool {
    matches!(c, 0x3400..=0x4dbf | 0x4e00..=0x9fff)
}

// A single run in these blocks can take longer than a frame to measure.
// This only selects the layout thread. Font lookup has its own tests (LLP 1197 D2).
fn costly_scalar(c: char) -> bool {
    matches!(c as u32,
        0x07c0..=0x07ff | 0x0840..=0x085f | 0x0d80..=0x0dff | 0x0f00..=0x0fff |
        0x1700..=0x177f | 0x1800..=0x18af | 0x1900..=0x197f | 0x1a00..=0x1aaf |
        0x1b00..=0x1c4f | 0x2d30..=0x2d7f | 0xa800..=0xa8df | 0xa900..=0xa95f |
        0xa980..=0xaaff | 0xabc0..=0xabff | 0x10570..=0x105ff |
        0x10a00..=0x11fff | 0x12f90..=0x143ff | 0x16100..=0x16139 | 0x16a70..=0x16f9f |
        0x18b00..=0x18cff | 0x1bc00..=0x1bc9f | 0x1e000..=0x1e95f
    )
}

pub(super) fn defer_layout(units: usize, text: impl Iterator<Item = u16> + Clone) -> bool {
    const THRESHOLD: usize = 256;
    let slow = units >= THRESHOLD
        && char::decode_utf16(text.clone())
            .flatten()
            .filter(|&c| costly_scalar(c))
            .map(char::len_utf16)
            .sum::<usize>()
            >= THRESHOLD;
    if slow || units < DENSE_PARAGRAPH {
        return slow;
    }
    let mut after_ascii = false;
    let mut switches = 0;
    let counted = text.inspect(|&c| {
        if matches!(c, 0x30..=0x39 | 0x41..=0x5a | 0x61..=0x7a) {
            after_ascii = true;
        } else if after_ascii && han_or_hangul(c) {
            switches += 1;
            after_ascii = false;
        }
    });
    dense_fallback(units, counted) || switches * 32 >= units
}

fn dense_fallback(units: usize, text: impl Iterator<Item = u16>) -> bool {
    if units < MIN_LOCAL_LOOKUP {
        return false;
    }
    // Count both units of U+1F000..=U+1FBFF at the leading surrogate.
    let mut pictures = 0;
    let mut ideographs = 0;
    let mut others = 0;
    for c in text {
        match c {
            0xd83c..=0xd83e => pictures += 2,
            0xfe0f => pictures += 1,
            c if units >= DENSE_PARAGRAPH && han(c) => ideographs += 1,
            c if han(c) || syllable_or_punctuation(c) => others += 1,
            c if bmp_picture(c) => pictures += 1,
            _ => (),
        }
    }
    // Below the worker threshold, count Han only alongside pictures.
    // Count at most one other qualifying unit per picture unit.
    (pictures + ideographs + others.min(pictures)) * 3 >= units * 2
}

impl Table {
    fn for_text(text: &[u16], stop: Option<&Arc<AtomicBool>>) -> Option<Arc<Self>> {
        // On the worker, a repeated font request is also a chance to
        // stop a stale measurement before shaping thousands of runs.
        let reuse = frequent(text)
            || (stop.is_some() && text.len() >= 16_384 && recurring_labels(text, Sample::Pairs));
        let dense = dense_fallback(text.len(), text.iter().copied());
        // Installing a fallback just to cancel slows down ordinary mixed text.
        (reuse || dense).then(|| {
            Arc::new(Self {
                stop: stop.cloned(),
                reuse,
                dense,
                ..Default::default()
            })
        })
    }
}

fn syllable_or_punctuation(c: u16) -> bool {
    matches!(
        c,
        0x3041..=0x3096 | 0x30a1..=0x30fa | 0xac00..=0xd7a3 | 0x3001 | 0x3002 | 0xff0c
    )
}

// The end of a surrogate pair alone cannot establish a break. Always
// check the next character too, to keep flags, marks and joins intact.
fn after_picture(text: &[u16], i: usize) -> bool {
    text[i - 1] == 0xfe0f
        || bmp_picture(text[i - 1])
        || matches!(&text[i - 2..i], [0xd83c..=0xd83e, 0xdc00..=0xdfff])
}

fn before_picture(text: &[u16], i: usize) -> bool {
    after_picture(text, i)
        && char::decode_utf16(text[i..].iter().copied())
            .next()
            .is_some_and(|c| c.is_ok_and(exact_text_tables::is_extended_pictographic))
}

// DirectWrite can scan the remaining paragraph on each font change.
// Shorten the request while keeping the entire source and original offset.
unsafe fn prefix(
    source: &IDWriteTextAnalysisSource,
    start: u32,
    count: u32,
    first: u32,
) -> Option<u32> {
    if count <= first + 8 {
        return None;
    }
    let mut n = 0;
    let mut p = std::ptr::null_mut();
    source.GetTextAtPosition(start, &mut p, &mut n).ok()?;
    if n < count || p.is_null() {
        return None;
    }
    let last = (first + 32).min(count - 1);
    let text = std::slice::from_raw_parts(p, count.min(last + 2) as usize);
    (first as usize..=last as usize)
        .find(|&i| (han(text[i - 1]) && han(text[i])) || before_picture(text, i))
        // Alternating text and emoji can leave no two pictures or ideographs together.
        .or_else(|| {
            (first as usize..=last as usize).find(|&i| {
                (han(text[i]) || syllable_or_punctuation(text[i])) && after_picture(text, i)
            })
        })
        .map(|i| i as u32)
}

// A long run can reach the cut. Try a larger range before paying
// for the whole paragraph. No shortened answer enters the cache.
unsafe fn short_mapping(
    source: &IDWriteTextAnalysisSource,
    start: u32,
    count: u32,
    mut map: impl FnMut(u32) -> Result<Mapping>,
) -> Option<Mapping> {
    for first in [32, 128, 512] {
        if let Some(n) = prefix(source, start, count, first) {
            let reply = map(n).ok()?;
            if reply.font.is_none() || reply.length == 0 {
                return None;
            }
            if reply.length <= n - 8 {
                return Some(reply);
            }
        }
    }
    None
}

// DirectWrite can pass an isolated piece of the paragraph. A prefix of
// a larger source is different even if its first characters agree.
unsafe fn request(
    source: &IDWriteTextAnalysisSource,
    count: u32,
    collection: Option<&IDWriteFontCollection>,
    family: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    style: DWRITE_FONT_STYLE,
    stretch: DWRITE_FONT_STRETCH,
) -> Option<(Lookup, Options)> {
    if !(1..=16).contains(&count) {
        return None;
    }
    let mut n = 0;
    let mut p = std::ptr::null_mut();
    source.GetTextAtPosition(0, &mut p, &mut n).ok()?;
    if n != count || p.is_null() {
        return None;
    }
    let text = std::slice::from_raw_parts(p, n as usize).into();
    source.GetTextAtPosition(count, &mut p, &mut n).ok()?;
    if n != 0 {
        return None;
    }
    let mut locale = std::ptr::null_mut();
    source.GetLocaleName(0, &mut n, &mut locale).ok()?;
    if n < count {
        return None;
    }
    let name = |p: PCWSTR| -> Option<Option<Box<[u16]>>> {
        if p.is_null() {
            return Some(None);
        }
        let units = p.as_wide();
        (units.len() <= 32).then(|| Some(units.into()))
    };
    let locale = name(PCWSTR(locale))?;
    let family = name(family)?;
    let mut numbers = None;
    source.GetNumberSubstitution(0, &mut n, &mut numbers).ok()?;
    if n < count {
        return None;
    }
    Some((
        Lookup {
            text,
            weight: weight.0,
            style: style.0,
        },
        Options {
            locale,
            numbers,
            direction: source.GetParagraphReadingDirection(),
            collection: collection.cloned(),
            family,
            stretch,
        },
    ))
}

#[implement(IDWriteFontFallback1)]
struct Local {
    system: IDWriteFontFallback1,
    table: Weak<Table>,
}

impl Local {
    fn active(&self) -> Result<Option<Arc<Table>>> {
        let table = self.table.upgrade();
        if let Some(stop) = table.as_ref().and_then(|t| t.stop.as_ref()) {
            if stop.load(Relaxed) {
                return Err(windows::Win32::Foundation::E_ABORT.into());
            }
        }
        Ok(table)
    }

    unsafe fn new(factory: &IDWriteFactory, table: &Arc<Table>) -> Option<ComObject<Self>> {
        let system = factory
            .cast::<IDWriteFactory2>()
            .ok()?
            .GetSystemFontFallback()
            .ok()?
            .cast()
            .ok()?;
        Some(ComObject::new(Self {
            system,
            table: Arc::downgrade(table),
        }))
    }
}

impl IDWriteFontFallback_Impl for Local_Impl {
    fn MapCharacters(
        &self,
        source: Ref<IDWriteTextAnalysisSource>,
        start: u32,
        count: u32,
        collection: Ref<IDWriteFontCollection>,
        family: &PCWSTR,
        weight: DWRITE_FONT_WEIGHT,
        style: DWRITE_FONT_STYLE,
        stretch: DWRITE_FONT_STRETCH,
        length: *mut u32,
        font: OutRef<IDWriteFont>,
        scale: *mut f32,
    ) -> Result<()> {
        unsafe {
            let source = source.ok()?;
            let collection = collection.as_ref();
            let table = self.active()?;
            let key = table
                .as_ref()
                .filter(|t| t.reuse && start == 0)
                .and_then(|table| {
                    let (lookup, options) =
                        request(source, count, collection, *family, weight, style, stretch)?;
                    let saved = table.options.get_or_init(|| options.clone());
                    (saved == &options).then_some(lookup)
                });
            let hit = key
                .as_ref()
                .and_then(|key| table.as_ref()?.by_text.try_lock().ok()?.get(key).cloned());
            if let Some(hit) = hit {
                *length = hit.length;
                *scale = hit.scale;
                return font.write(hit.font);
            }
            let system: &IDWriteFontFallback = &self.system;
            let map = |units| -> Result<Mapping> {
                let mut reply = Mapping::default();
                system.MapCharacters(
                    source,
                    start,
                    units,
                    collection,
                    *family,
                    weight,
                    style,
                    stretch,
                    &mut reply.length,
                    &mut reply.font,
                    &mut reply.scale,
                )?;
                Ok(reply)
            };
            let short = table
                .as_ref()
                .filter(|t| t.dense)
                .and_then(|_| short_mapping(source, start, count, map));
            let reply = match short {
                Some(reply) => reply,
                None => map(count)?,
            };
            if let (Some(table), Some(key)) = (table, key) {
                if let Ok(mut entries) = table.by_text.try_lock() {
                    if entries.len() < 1024 {
                        entries.insert(key, reply.clone());
                    }
                }
            }
            *length = reply.length;
            *scale = reply.scale;
            font.write(reply.font)
        }
    }
}

// Keep axis-aware requests on the system path.
impl IDWriteFontFallback1_Impl for Local_Impl {
    fn MapCharacters(
        &self,
        source: Ref<IDWriteTextAnalysisSource>,
        start: u32,
        count: u32,
        collection: Ref<IDWriteFontCollection>,
        family: &PCWSTR,
        axes: *const DWRITE_FONT_AXIS_VALUE,
        n: u32,
        length: *mut u32,
        scale: *mut f32,
        font: OutRef<IDWriteFontFace5>,
    ) -> Result<()> {
        unsafe {
            self.active()?;
            let mut mapped = None;
            let values = if n == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(axes, n as usize)
            };
            self.system.MapCharacters(
                source.ok()?,
                start,
                count,
                collection.as_ref(),
                *family,
                values,
                length,
                scale,
                &mut mapped,
            )?;
            font.write(mapped)
        }
    }
}

fn han_or_hangul(c: u16) -> bool {
    han(c) || matches!(c, 0xac00..=0xd7a3)
}

fn label_unit(c: u16) -> bool {
    han_or_hangul(c)
        || matches!(c, 0x0900..=0x0eff | 0x1000..=0x109f | 0xff66..=0xffdc)
        || (c >= 0x0700
            && char::from_u32(u32::from(c)).is_some_and(|ch| {
                matches!(
                    script(ch),
                    Script::Bopomofo
                        | Script::Braille
                        | Script::CanadianAboriginal
                        | Script::Cherokee
                        | Script::Ethiopic
                        | Script::Han
                        | Script::Mandaic
                        | Script::Nko
                        | Script::Samaritan
                        | Script::Syriac
                        | Script::Thaana
                        | Script::Vai
                        | Script::Yi
                )
            }))
}

fn frequent(text: &[u16]) -> bool {
    if text.len() < MIN_LOCAL_LOOKUP {
        return false;
    }
    // Transitions into and out of kana or Khmer often produce many
    // short requests. Long uninterrupted runs rarely repeat one.
    let short = |c| matches!(c, 0x3040..=0x30ff | 0x1780..=0x17ff);
    let mut transitions = 0;
    let mut units = 0;
    let mut ideographs = 0;
    let mut supplementary = 0;
    for w in text.windows(2) {
        transitions += usize::from(short(w[0]) != short(w[1]));
        units += usize::from(label_unit(w[1]));
        ideographs += usize::from(han(w[1]));
        // Leading surrogates for planes 2 and 3. Check the actual
        // character before counting a recurring Han label.
        supplementary += usize::from(matches!(w[1], 0xd840..=0xd8bf));
    }
    let threshold = text.len() / 32;
    transitions >= text.len() / 8
        || (units > threshold && recurring_labels(text, Sample::Labels))
        || (supplementary >= threshold && recurring_labels(text, Sample::Supplementary))
        // Han can alternate with another label script, even without spaces.
        || (ideographs > threshold && units > ideographs && recurring_labels(text, Sample::Han))
}

enum Sample {
    Labels,
    Supplementary,
    Han,
    Pairs,
}

// Distinct names can alternate scripts just as often as repeated ones.
// This sample only decides whether to try caching whole font requests.
fn recurring_labels(text: &[u16], sample: Sample) -> bool {
    let label: fn(u16) -> bool = match sample {
        Sample::Labels => label_unit,
        Sample::Supplementary => |c| matches!(c, 0xd800..=0xdfff),
        Sample::Han => han,
        Sample::Pairs => |c| matches!(c, 0x0590..=0x06ff),
    };
    let paired = matches!(sample, Sample::Pairs);
    let separates = |run: &[u16]| {
        if paired {
            return run.len() <= 16
                && char::decode_utf16(run.iter().copied()).any(|c| {
                    c.is_ok_and(|ch| ch.is_alphabetic() && bidi_class(ch) == BidiClass::L)
                });
        }
        run.iter().any(|&c| {
            matches!(c, 0x09 | 0x200b | 0x2028 | 0x2029)
                || char::from_u32(u32::from(c)).is_some_and(char::is_alphabetic)
        })
    };
    let mut saved = [(&[][..], &[][..]); 16];
    let mut next = 0;
    let mut hits = 0;
    let mut preceding = None;
    for run in text.chunk_by(|a, b| label(*a) == label(*b)) {
        if !label(run[0]) {
            preceding = separates(run).then_some(run);
        } else if let Some(prefix) = preceding {
            if run.len() > 16 {
                continue;
            }
            if matches!(sample, Sample::Supplementary)
                && !matches!(char::decode_utf16(run.iter().copied()).next(), Some(Ok(ch)) if script(ch)==Script::Han)
            {
                continue;
            }
            // Numbered Latin labels can make each adjacent request unique.
            let key = (if paired { prefix } else { &[][..] }, run);
            if saved.contains(&key) {
                hits += 1;
                if hits >= text.len() / 32 {
                    return true;
                }
            } else {
                saved[next] = key;
                next = (next + 1) % saved.len();
            }
        }
    }
    false
}

pub(super) fn measure(
    factory: &IDWriteFactory,
    layout: &IDWriteTextLayout,
    text: &[u16],
    stop: Option<&Arc<AtomicBool>>,
) -> Result<DWRITE_TEXT_METRICS> {
    unsafe {
        // The layout can outlive measurement. Give the callback only a
        // weak reference so text and font objects expire on every exit.
        let table = Table::for_text(text, stop);
        if let Some(local) = table.as_ref().and_then(|t| Local::new(factory, t)) {
            if let Ok(v) = layout.cast::<IDWriteTextLayout2>() {
                v.SetFontFallback(&local.to_interface::<IDWriteFontFallback1>())?;
            }
        }
        if stop.is_some_and(|flag| flag.load(Relaxed)) {
            return Err(windows::Win32::Foundation::E_ABORT.into());
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        Ok(metrics)
    }
}
