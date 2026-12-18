//! Heap held by each engine at Notes' phase boundaries (LLP 1190 C9.2): the cold open, the
//! list's reply, the press to the detail, a typed character and Back, at 10, 1,000 and 10,000
//! notes, on the current engine and on the core as its product links it. A counting
//! allocator over the platform's reads the bytes live at each boundary and the most live
//! since the one before; the host's applied scene is held on both and counted on both.
use exact_core_cost::drive::notes_phases;
use exact_core_cost::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    /// The bytes this thread allocated less those it freed: a reading of a session the
    /// thread drives alone, which another test's allocations and frees do not move.
    static OWN: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}
// Every block comes from the platform allocator; the counters only add and subtract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(live, Relaxed);
            let _ = OWN.try_with(|own| own.set(own.get() + l.size() as isize));
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Relaxed);
        let _ = OWN.try_with(|own| own.set(own.get() - l.size() as isize));
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;
/// The counters are the process's, so one reading runs at a time.
static READING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Each phase's bytes live at its end and most live during it, above `floor`.
fn phases<E: exact_engine_api::Engine>(
    make: impl FnOnce() -> E,
    n: usize,
) -> Vec<(String, usize, usize)> {
    let floor = LIVE.load(Relaxed);
    PEAK.store(floor, Relaxed);
    let mut out = vec![];
    notes_phases(make(), n, |phase, _| {
        let live = LIVE.load(Relaxed);
        out.push((phase.to_string(), live - floor, PEAK.load(Relaxed) - floor));
        PEAK.store(live, Relaxed);
    });
    out
}

/// The largest permitted growth in live heap per added note after typing, from
/// 10 to 10,000 notes with two boxes per note and the applied host scene held.
pub const CORE_BYTES_A_NOTE: usize = 11_989;
/// The growth read while each slot column reserved its whole page directory at its first
/// row, and by how much this core's is over it: a column's directory now grows to the pages
/// it addresses, 8 bytes a page of 64 slots. Reserved whole, the directories sat in the
/// open's bytes, read at 10 notes, and added nothing a note; grown, they add 5 bytes a note,
/// and the core holds 441,792 bytes less at 10 notes and 390,208 less at 10,000.
const RESERVED_BYTES_A_NOTE: usize = 11_764;
const DIRECTORY_BYTES_A_NOTE: usize = 5;
/// The reserved reading restated at 11,780: each node of the solvers' tree keeps two
/// 4-byte counts of the intrinsic sizing keywords below it that a flex container consumes
/// or no box reads, 176 bytes a node where it was 168, and a note has two boxes.
const KEYWORD_BYTES_A_NOTE: usize = 16;
/// The reading restated at 11,418: a layout row keeps its inherited inputs' consumers in one
/// list and one inheriting neighbour on each side, where it kept a consumer and two
/// neighbours, 12-byte slot references, for each of seven inputs, and a note has two boxes.
const ROW_BYTES_A_NOTE: usize = 367;
/// The reading restated at 9,462: rows styled alike hold one computed style and one style
/// program between them, a declared tree's parent keeps no index of its keys, a parent's
/// children mounted in order are one span of its order, and the pending delta's records
/// of the first revision are given back in the take that releases them. 1,950 of the
/// 1,956 bytes are held to; the reading moves by a byte or two with the division.
const MOUNTED_BYTES_A_NOTE: usize = 1_950;
/// The reading restated at 9,478: a row's style is an entry of the layout seam's pool, a
/// 16-byte handle where it was an 8-byte pointer, so that a turn which has to allocate a
/// style can be refused it. A note has two boxes.
/// The reading restated at 8,710: a flex column lays out an independently sized static
/// block/button row in one pass when no descendant reads definite block size, keeping one
/// fragment per box instead of separate Measure and Layout fragments (768 bytes saved per
/// note; 750 held to).
const SINGLE_PASS_BYTES_A_NOTE: usize = 750;
/// Peak heap growth per added note during the list-reply phase (11,753 bytes read at
/// 10,000 notes; bounded at 12,000).
const PEAK_BYTES_A_NOTE: usize = 12_000;

#[test]
#[ignore = "release heap readings by phase at 10, 1,000 and 10,000 notes"]
fn notes_memory_by_phase() {
    assert!(!cfg!(debug_assertions), "read the heap in a release build");
    let _one = READING.lock().unwrap();
    let bytes = product::notes::BYTES;
    let plan = decode(bytes);
    let mut held = Vec::new();
    for n in [10, 1_000, 10_000] {
        let core = phases(|| product::notes::core(&plan), n);
        for (phase, cl, cp) in &core {
            let line = serde_json::json!({"n": n, "phase": phase,
                "core_live": cl, "core_peak": cp});
            println!("PHASE {line}");
        }
        held.push((n, core[3].1, core[1].2));
    }
    let (small, large) = (held[0].1, held.last().unwrap().1);
    let a_note = (large - small) / (10_000 - 10);
    let peak_a_note = (held.last().unwrap().2 - held[0].2) / (10_000 - 10);
    println!("CORE a note after typing: {a_note} bytes, list-reply peak: {peak_a_note} bytes/note");
    assert!(a_note <= CORE_BYTES_A_NOTE, "{a_note} bytes a note");
    let grown = RESERVED_BYTES_A_NOTE + KEYWORD_BYTES_A_NOTE + DIRECTORY_BYTES_A_NOTE
        - ROW_BYTES_A_NOTE
        - MOUNTED_BYTES_A_NOTE
        + 16
        - SINGLE_PASS_BYTES_A_NOTE;
    assert!(a_note <= grown, "{a_note} bytes a note, over {grown}");
    assert!(
        peak_a_note <= PEAK_BYTES_A_NOTE,
        "{peak_a_note} peak bytes a note, over {PEAK_BYTES_A_NOTE}"
    );
}

/// The bytes the core holds through its first presented revision of `n` rows, with the
/// host's applied scene, above what was live before the engine was made.
fn first_revision_held(plan: &std::rc::Rc<exact_plan::Plan>, n: usize) -> usize {
    let floor = LIVE.load(Relaxed);
    let mut held = 0;
    let o = drive::Options {
        frames: false,
        ..Default::default()
    };
    let e = product::rows::core(plan);
    drive::rows_op_with(
        e,
        n,
        drive::Op::Boot,
        |_| held = LIVE.load(Relaxed) - floor,
        &o,
    );
    held
}

/// A column's directory grows to the last page it addresses (LLP 1190 C1).
/// Reserving all 1,024 pointers for one column would exceed the one-row limit.
#[test]
fn the_first_revision_holds_what_its_rows_use() {
    // The lock is taken first and released last, so the plan is freed under it.
    let _one = READING.lock().unwrap();
    let plan = decode(product::rows::BYTES);
    let one = first_revision_held(&plan, 1);
    let many = first_revision_held(&plan, 10_000);
    let a_row = (many - one) / 9_999;
    println!("HELD first revision: one row {one} bytes, 10,000 rows {many}, {a_row} a row");
    assert!(one <= FIRST_REVISION_ONE_ROW, "{one} bytes at one row");
    assert!(a_row <= FIRST_REVISION_A_ROW, "{a_row} bytes a row");
}
/// The first revision holds 148,177 bytes in release and 148,689 in
/// development on arm64 macOS. Leave less than one full directory spare.
const FIRST_REVISION_ONE_ROW: usize = 155_000;
/// Each additional row costs 6,202 bytes in release and 6,244 in development.
const FIRST_REVISION_A_ROW: usize = 6_600;

/// The bytes this thread holds: what the session it drives holds, above a floor read
/// before the session was made.
fn own() -> isize {
    OWN.with(|own| own.get())
}

/// The bytes the core holds on Hello after each count of clock turns in `marks`, read on
/// one session whose host forgets every turn it has read, as a host that keeps no turn
/// record does, by this thread's own count.
fn held_after_turns(plan: &std::rc::Rc<exact_plan::Plan>, marks: &[u64]) -> Vec<isize> {
    use exact_engine_api::{Engine, Event, Verdict};
    let mut out = Vec::with_capacity(marks.len());
    let floor = own();
    let mut e = product::hello::core(plan);
    e.open("/").unwrap();
    for turn in 1..=*marks.last().unwrap() {
        let tick = Event::Clock { by_ms: Some(5.) };
        assert_eq!(e.post(tick), Verdict::Queued);
        e.run();
        let next = e.next_turn_index();
        e.forget_turns(next);
        if marks.contains(&turn) {
            out.push(own() - floor);
        }
    }
    out
}

/// The bytes the core holds on Hello after `n` clock turns that a host reads and then
/// forgets at once, as a host that reads its turn record in batches does, by this thread's
/// own count.
fn held_after_backlog(plan: &std::rc::Rc<exact_plan::Plan>, n: u64) -> isize {
    use exact_engine_api::{Engine, Event, Verdict};
    let floor = own();
    let mut e = product::hello::core(plan);
    e.open("/").unwrap();
    for _ in 0..n {
        let tick = Event::Clock { by_ms: Some(5.) };
        assert_eq!(e.post(tick), Verdict::Queued);
        e.run();
    }
    let next = e.next_turn_index();
    e.forget_turns(next);
    own() - floor
}

/// Forgetting a backlog releases its storage: a session whose host forgets 4,096 turns at
/// once holds what one whose host forgets each turn as it reads it holds. A record list
/// that keeps the room its backlog grew to holds that room for the session's life.
#[test]
fn a_forgotten_backlog_holds_what_turn_by_turn_forgetting_holds() {
    // The lock is taken first and released last, so the plan is freed under it.
    let _one = READING.lock().unwrap();
    let plan = decode(product::hello::BYTES);
    // What the process allocates once, on its first session, is held by neither reading.
    held_after_backlog(&plan, 1);
    let each = held_after_turns(&plan, &[4_096])[0];
    let at_once = held_after_backlog(&plan, 4_096);
    println!("HELD after 4,096 turns forgotten one at a time {each}, at once {at_once} bytes");
    assert_eq!(at_once, each, "bytes held after forgetting a backlog");
}

/// What a long session holds is bounded by what is live (LLP 1190 C10, `turns`): a host
/// that forgets each turn it has read leaves the core the newest turn alone, so 4,096
/// turns hold what 64 do. A core that keeps every turn holds each turn's record more.
#[test]
fn a_long_session_holds_what_is_live() {
    // The lock is taken first and released last, so the plan is freed under it.
    let _one = READING.lock().unwrap();
    let plan = decode(product::hello::BYTES);
    let held = held_after_turns(&plan, &[64, 4_096]);
    println!("HELD after 64 and 4,096 forgotten turns: {held:?} bytes");
    assert_eq!(held[0], held[1], "bytes held after 64 and 4,096 turns");
}

/// The bytes the core holds on Hello with a counting button after each count of presses
/// in `marks`, read on one session whose host forgets every turn it has read, by this
/// thread's own count.
fn held_after_presses(plan: &std::rc::Rc<exact_plan::Plan>, marks: &[u64]) -> Vec<isize> {
    use exact_engine_api::{Engine, Event, Verdict};
    let mut out = Vec::with_capacity(marks.len());
    let floor = own();
    let mut e = product::press::core(plan);
    e.open("/").unwrap();
    let node = drive::find(&mut e, "press");
    for press in 1..=*marks.last().unwrap() {
        assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(e.run(), Verdict::Accepted, "press {press}");
        let next = e.next_turn_index();
        e.forget_turns(next);
        if marks.contains(&press) {
            out.push(own() - floor);
        }
    }
    out
}

/// Forgetting turns reclaims the core's own record of each: a session whose host presses a
/// button 4,096 times and forgets each turn it has read holds what it held after one press.
/// A core that keeps each transaction's outcome holds it for the session's life.
#[test]
fn forgotten_presses_hold_what_one_press_holds() {
    // The lock is taken first and released last, so the plan is freed under it.
    let _one = READING.lock().unwrap();
    let plan = decode(product::press::BYTES);
    // What the process allocates once, on its first session, is held by neither reading.
    held_after_presses(&plan, &[1]);
    let held = held_after_presses(&plan, &[1, 4_096]);
    println!("HELD after 1 and 4,096 forgotten presses: {held:?} bytes");
    assert_eq!(held[0], held[1], "bytes held after 1 and 4,096 presses");
}
