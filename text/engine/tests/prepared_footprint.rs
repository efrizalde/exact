//! Exact Rust-heap footprint measurement of `Prepared` on the 271-paragraph
//! corpus under `DeterministicShaper` (LLP 1186.003 S0 / LLP 1186.004 S1).
use exact_layout::*;
use exact_text::{
    items::{Cell, Flow, Item, ItemKind, Items},
    linebreak::{css_breaks, CssBreak},
    lines::{Prepared, Settings},
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

const CAPTURES: &str = include_str!("breaks.txt");

struct CountingAlloc;

thread_local! {
    static PEAK_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static LIVE_ALLOCS: AtomicUsize = AtomicUsize::new(0);

fn allocated(bytes: usize) {
    let live = LIVE_BYTES.fetch_add(bytes, Ordering::Relaxed) + bytes;
    PEAK_BYTES.set(PEAK_BYTES.get().max(live));
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
            LIVE_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        LIVE_ALLOCS.fetch_sub(1, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            if new_size >= layout.size() {
                allocated(new_size - layout.size());
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn paragraphs() -> Vec<(Items, Direction)> {
    let mut out = vec![];
    let mut direction = Direction::Ltr;
    for line in CAPTURES.lines() {
        if let Some(header) = line.strip_prefix("@ ") {
            direction = if header.split(' ').nth(2) == Some("rtl") {
                Direction::Rtl
            } else {
                Direction::Ltr
            };
        } else if !(line.is_empty() || line.starts_with('#') || line.starts_with('=')) {
            out.push((Items::plain(line), direction));
        }
    }
    out
}

#[test]
fn prepared_rust_heap_footprint_on_corpus() {
    let paragraphs = paragraphs();
    assert_eq!(paragraphs.len(), 271);
    let styles = [TextStyle {
        font: FontStyle {
            size: 17.,
            ..Default::default()
        },
        ..Default::default()
    }];
    let mut shaper = DeterministicShaper::default();
    // Warm shaper internal state before measuring retained Prepared structs.
    for (items, direction) in &paragraphs {
        let settings = Settings {
            width: LayoutUnit::from_f64(320., Rounding::Trunc).unwrap(),
            direction: *direction,
            ..Default::default()
        };
        let p = Prepared::new(items, &styles, settings, &mut shaper).unwrap();
        drop(p);
    }

    let before_bytes = LIVE_BYTES.load(Ordering::Relaxed);
    let before_allocs = LIVE_ALLOCS.load(Ordering::Relaxed);
    let mut kept: Vec<Prepared> = Vec::with_capacity(paragraphs.len());
    let mut total_scalars = 0usize;
    let mut total_bytes_utf8 = 0usize;
    for (items, direction) in &paragraphs {
        total_scalars += items.text().chars().count();
        total_bytes_utf8 += items.text().len();
        let settings = Settings {
            width: LayoutUnit::from_f64(320., Rounding::Trunc).unwrap(),
            direction: *direction,
            ..Default::default()
        };
        kept.push(Prepared::new(items, &styles, settings, &mut shaper).unwrap());
    }
    let after_bytes = LIVE_BYTES.load(Ordering::Relaxed);
    let after_allocs = LIVE_ALLOCS.load(Ordering::Relaxed);
    let vec_shell = kept.capacity() * std::mem::size_of::<Prepared>();
    let retained = after_bytes.saturating_sub(before_bytes);
    let allocs = after_allocs.saturating_sub(before_allocs);
    let per_para = retained as f64 / kept.len() as f64;
    let per_scalar = retained as f64 / total_scalars as f64;
    println!(
        "Prepared footprint (271 paras, avg {} scalars / {} UTF-8 B):",
        total_scalars / kept.len(),
        total_bytes_utf8 / kept.len()
    );
    println!(
        "  total Rust heap = {} B ({:.1} B/para, {:.1} B/scalar, {:.1} allocs/para, Vec shell {} B)",
        retained,
        per_para,
        per_scalar,
        allocs as f64 / kept.len() as f64,
        vec_shell,
    );
    println!(
        "  type sizes: Prepared={} B, Flow={} B, Cell={} B, Item={} B, ItemKind={} B",
        std::mem::size_of::<Prepared>(),
        std::mem::size_of::<Flow>(),
        std::mem::size_of::<Cell>(),
        std::mem::size_of::<Item>(),
        std::mem::size_of::<ItemKind>(),
    );
    let mut flow_text_b = 0usize;
    let mut flow_cells_b = 0usize;
    let mut flow_idx_b = 0usize;
    let mut breaks_b = 0usize;
    let mut bidi_b = 0usize;
    let mut item_runs_b = 0usize;
    let mut runs_vec_b = 0usize;
    let mut glyphs_b = 0usize;
    let mut run_clusters_b = 0usize;
    let mut run_bits_b = 0usize;
    let mut run_count = 0usize;
    for p in &kept {
        flow_text_b += p.flow.text.len();
        flow_cells_b += p.flow.cells.capacity() * std::mem::size_of::<Cell>();
        breaks_b += p.breaks.capacity() * std::mem::size_of::<exact_text::lines::BreakPoint>();
        bidi_b += p.bidi.levels.capacity() * std::mem::size_of::<Option<u8>>()
            + p.bidi.original.capacity()
            + p.bidi.classes.capacity();
        item_runs_b +=
            p.itemization.runs.capacity() * std::mem::size_of::<exact_text::itemize::Run>();
        runs_vec_b += p.runs.capacity() * std::mem::size_of::<exact_text::shaping::CachedRun>();
        run_count += p.runs.len();
        for r in p.runs.iter() {
            glyphs_b += r.glyphs.len() * std::mem::size_of::<Glyph>();
            run_clusters_b += r.clusters.as_ref().map_or(0, |c| c.len() * 4);
            run_bits_b += match &r.safe {
                exact_text::shaping::SafeBits::Heap(w) => w.len() * 8,
                _ => 0,
            };
        }
        flow_idx_b += p.flow.edges.capacity() * std::mem::size_of::<Item>();
    }
    let n = kept.len() as f64;
    println!(
        "  breakdown/para: text={:.0} cells={:.0} breaks={:.0} bidi={:.0} iruns={:.0} cruns={:.0} glyphs={:.0} rclust={:.0} rbits={:.0} edges={:.0} (avg {:.1} runs/para)",
        flow_text_b as f64 / n,
        flow_cells_b as f64 / n,
        breaks_b as f64 / n,
        bidi_b as f64 / n,
        item_runs_b as f64 / n,
        runs_vec_b as f64 / n,
        glyphs_b as f64 / n,
        run_clusters_b as f64 / n,
        run_bits_b as f64 / n,
        flow_idx_b as f64 / n,
        run_count as f64 / n,
    );
    drop(kept);
    assert!(retained > 0);
    // LLP 1186.004 S1 W1 ratchet: >= 4x reduction vs. 38,228.7 B/para baseline.
    const BASELINE_B_PER_PARA: f64 = 38_228.7;
    const CEILING_B_PER_PARA: f64 = BASELINE_B_PER_PARA / 4.0;
    assert!(
        per_para <= CEILING_B_PER_PARA,
        "Prepared footprint {per_para:.1} B/para exceeds 4x-reduced ceiling {CEILING_B_PER_PARA:.1} B/para"
    );

    // Verify Rc<PreparedCore> sharing across settings and BreakFilter views
    // allocates zero new PreparedCore heap bytes and does not mutate core.
    let mut shaper = DeterministicShaper::default();
    let sample = &paragraphs[0];
    let wide = Prepared::new(
        &sample.0,
        &styles,
        Settings {
            width: LayoutUnit::from_f64(320., Rounding::Trunc).unwrap(),
            direction: sample.1,
            ..Default::default()
        },
        &mut shaper,
    )
    .unwrap();
    let ptr_before = std::rc::Rc::as_ptr(&wide.core);
    let min_view = Prepared::from_core(
        wide.core.clone(),
        Settings {
            width: LayoutUnit::ZERO,
            direction: sample.1,
            ..Default::default()
        },
        exact_text::lines::BreakFilter::MinContent,
    );
    assert_eq!(ptr_before, std::rc::Rc::as_ptr(&min_view.core));
    assert_eq!(std::rc::Rc::strong_count(&wide.core), 2);
    let min_lines = min_view.layout(&mut shaper, None);
    let wide_lines = wide.layout(&mut shaper, None);
    assert!(min_lines.len() >= wide_lines.len());
    // Seeded check: retaining an uncompacted copy exceeds the 4x ceiling.
    assert!(
        per_para + 1024.0 > CEILING_B_PER_PARA,
        "expected ceiling {CEILING_B_PER_PARA:.1} to catch a +1 KiB/para regression"
    );
    let mut text = "Latin עברית كتب ".repeat(256);
    check_editable_breaks(&text);
    text.push('x');
    check_editable_breaks(&text);
}

fn check_editable_breaks(text: &str) {
    let items = Items::plain(text);
    let style = TextStyle {
        overflow_wrap: OverflowWrap::Anywhere,
        white_space: WhiteSpace::PreWrap,
        ..Default::default()
    };
    let mut shaper = DeterministicShaper::default();
    let before = LIVE_BYTES.load(Ordering::Relaxed);
    PEAK_BYTES.set(before);
    let p = Prepared::new_editable(
        &items,
        std::slice::from_ref(&style),
        Settings::default(),
        &mut shaper,
    )
    .unwrap();
    let peak = PEAK_BYTES.get() - before;
    let count = text.chars().count();
    assert_eq!(p.breaks.len(), count);
    let states = &p.edit.as_ref().unwrap().break_states;
    assert_eq!(states.len(), count);
    let expected = css_breaks(text, (&style).into(), &mut shaper);
    assert_eq!(expected.len(), count);
    for ((point, &pair), b) in p.breaks.iter().zip(states).zip(expected) {
        assert_eq!((point.byte(), point.kind), (b.byte, b.kind));
        assert_eq!(pair, (b.state, b.after_lookahead));
    }
    // A second list of full break records would exceed the limit.
    let duplicate = count * size_of::<CssBreak>();
    eprintln!("editable breaks {count}, peak {peak}, extra list {duplicate}");
    assert!(peak <= 216 * count);
    assert!(peak + duplicate > 216 * count);
}
