//! Arrival (LLP 1183.006 B7, B8; §3 law 6 on records): each record of `start`
//! is checked by its digest and opened with the reader, and its rows are written
//! into its layer in the catalogue's order, never more than the bound a step,
//! with nothing allocated a step once warm and no work once every record is in.

use exact_game_asset::catalogue::{self, Cells, Entry, Place};
use exact_game_asset::record::{self, Cut, ReadSeed, Rect, Sampling};
use exact_game_asset::{Arrival, Kind, Placed, Refused, Shelf, Target, START};
use exact_game_core::data::Hasher;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
thread_local!(static ALLOCATED: Cell<u64> = const { Cell::new(0) });
// SAFETY: every call is passed to the system allocator unchanged; the count is
// this thread's own.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

fn hash(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

const SIDE: u32 = 24;

/// Picture `i`, `SIDE` square: the first of 16 colours, written as a palette,
/// the others of more than 256, as rows of differences.
fn pixels(i: u32) -> Vec<u8> {
    let at = |x: u32, y: u32| match i {
        0 => [x % 4 * 60, y % 4 * 60, 9, 255],
        _ => [x * 9 + i, y * 7, x ^ y ^ i, 255],
    };
    (0..SIDE * SIDE)
        .flat_map(|p| at(p % SIDE, p / SIDE).map(|v| v as u8))
        .collect()
}

/// The visits of checking the data of `n` pictures once: the palette
/// picture's indices, and each row's four cells and the one past them.
fn checked_once(n: u32) -> u64 {
    u64::from(SIDE * SIDE) + u64::from(n) * 5
}

/// `n` pictures of `start`, each alone in a layer of the nearest array, and one
/// of another group; their records by digest.
fn pictures(n: u32) -> (Vec<u8>, Vec<(u64, Vec<u8>)>) {
    let mut records = Vec::new();
    let mut entries: Vec<Entry> = (0..=n)
        .map(|i| {
            let cut = Cut::Grid { cols: 2, rows: 2 };
            let bytes = record::write_picture([SIDE; 2], Sampling::Nearest, 0, cut, &pixels(i));
            let (digest, len) = (hash(&bytes), bytes.len() as u32);
            records.push((digest, bytes));
            Entry {
                handle: 1000 + u64::from(i),
                digest,
                group: [START, 77][usize::from(i == n)],
                bytes: len,
                kind: Kind::Picture,
                place: Place::Nearest,
                sampling: Sampling::Nearest,
                border: 0,
                layer: i.min(n - 1),
                origin: [0, 0],
                size: [SIDE; 2],
                cells: Cells::Grid([2, 2]),
                keepers: 0,
            }
        })
        .collect();
    entries.sort_by_key(|e| e.handle);
    records.pop();
    (catalogue::write(SIDE, [n, 0], &entries, &[]), records)
}

/// Layers as a producer keeps them, and the bytes each step wrote.
struct Layers(Vec<Vec<u8>>, Vec<usize>);

impl Layers {
    fn write(&mut self, target: Target, [x, y, w, h]: [u32; 4], rows: &[u8]) {
        let Target::Array(_, layer) = target else {
            panic!("a picture of an array written as a producer's own")
        };
        let pitch = w as usize * 4;
        for (r, from) in rows.chunks_exact(pitch).enumerate().take(h as usize) {
            let at = ((y as usize + r) * SIDE as usize + x as usize) * 4;
            self.0[layer as usize][at..at + pitch].copy_from_slice(from);
        }
        *self.1.last_mut().expect("a step") += rows.len();
    }
}

/// Steps `arrival` until every record is in: the bytes of each step.
fn arrive(arrival: &mut Arrival, layers: &mut Layers) -> Result<(), Refused> {
    for _ in 0..10_000 {
        layers.1.push(0);
        if arrival
            .step(&mut |t, r, b| layers.write(t, r, b))
            .map_err(|e| e.0)?
        {
            return Ok(());
        }
    }
    panic!("arrival never ended")
}

fn begun(n: u32, bound: u32, seed: Option<ReadSeed>) -> (Shelf, Arrival, Vec<(u64, Vec<u8>)>) {
    let (catalogue, records) = pictures(n);
    let shelf = Shelf::default();
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut arrival = Arrival::begin(&shelf, catalogue, bound).expect("a catalogue");
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        arrival.seed(seed);
    }
    #[cfg(not(debug_assertions))]
    assert!(
        seed.is_none(),
        "a seed is planted in a development build alone"
    );
    (shelf, arrival, records)
}

/// Arrives `n` pictures under a bound of `rows` rows: what each step wrote,
/// the rows decoded and whether the layers hold each picture.
fn run(n: u32, rows: u32, seed: Option<ReadSeed>) -> Result<(Vec<usize>, u64, bool), Refused> {
    let (layers, arrival, held) = arrived(n, rows, seed)?;
    Ok((layers.1, arrival.rows, held))
}

fn arrived(n: u32, rows: u32, seed: Option<ReadSeed>) -> Result<(Layers, Arrival, bool), Refused> {
    let (shelf, mut arrival, records) = begun(n, rows * SIDE * 4, seed);
    let wanted: Vec<u64> = arrival.wanted().collect();
    assert_eq!(wanted, records.iter().map(|r| r.0).collect::<Vec<_>>());
    assert_eq!(
        shelf.find(1000, 0),
        None,
        "nothing is found before it arrives"
    );
    for (digest, bytes) in records {
        arrival.record(digest, bytes).map_err(|e| e.0)?;
    }
    let mut layers = Layers(
        vec![vec![0; (SIDE * SIDE * 4) as usize]; n as usize],
        vec![],
    );
    arrive(&mut arrival, &mut layers)?;
    let held = (0..n).all(|i| layers.0[i as usize] == pixels(i));
    let placed: Placed = (Sampling::Nearest, 1, [12, 12, 12, 12]);
    assert_eq!(shelf.placed(1001, 3), Some(placed));
    let found = shelf.find(1001, 3).expect("arrived");
    let rect = Rect {
        name: 0,
        x: 12,
        y: 12,
        w: 12,
        h: 12,
        pivot: [6, 6],
    };
    assert_eq!(
        (found.place, found.rect),
        (Place::Nearest, rect),
        "its pivot kept"
    );
    assert_eq!(shelf.find(1000 + u64::from(n), 0), None, "another group's");
    Ok((layers, arrival, held))
}

#[test]
fn a_picture_row_over_budget_reports_the_upload_limit() {
    let (_, mut arrival, records) = begun(2, SIDE * 4 - 1, None);
    for (digest, bytes) in records {
        arrival.record(digest, bytes).unwrap();
    }
    let (error, _) = arrival
        .step(&mut |_, _, _| panic!("unexpected write"))
        .unwrap_err();
    assert_eq!(error.code(), "E0838");
    assert!(error.fix().contains("layer_bound"));
}

#[test]
fn every_record_is_written_into_its_layer_never_more_than_the_bound_a_step() {
    let (steps, rows, held) = run(4, 5, None).expect("arrives");
    assert!(held, "each layer holds its picture");
    let bound = (5 * SIDE * 4) as usize;
    assert!(steps.iter().all(|s| *s <= bound), "{steps:?}");
    assert!(
        steps.len() >= 4 * 24 / 5,
        "a picture larger than the bound takes several steps"
    );
    assert_eq!(rows, 4 * 24, "each row is decoded once");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_record_written_whole_is_refused_by_the_bound() {
    let (steps, ..) = run(4, 5, Some(ReadSeed::WrittenWhole)).expect("arrives");
    assert!(steps.iter().any(|s| *s > (5 * SIDE * 4) as usize));
}

/// The work of arrival at 4 and 32 pictures: rows decoded are the pictures'
/// rows, a step once warm allocates nothing, and a step once all is in decodes
/// nothing.
#[test]
fn arrival_work_is_its_rows_and_a_steady_step_does_none() {
    for n in [4, 32] {
        let (_, mut arrival, records) = begun(n, 3 * SIDE * 4, None);
        records
            .into_iter()
            .for_each(|(d, b)| arrival.record(d, b).expect("a record"));
        let mut layers = Layers(
            vec![vec![0; (SIDE * SIDE * 4) as usize]; n as usize],
            vec![0],
        );
        layers.1.reserve(10_000);
        arrival
            .step(&mut |t, r, b| layers.write(t, r, b))
            .expect("a step");
        let before = ALLOCATED.with(Cell::get);
        arrive(&mut arrival, &mut layers).expect("arrives");
        let allocated = ALLOCATED.with(Cell::get) - before;
        assert_eq!(allocated, 0, "a step once warm allocates nothing");
        assert_eq!(arrival.rows, u64::from(n * SIDE), "{n} pictures");
        let rows = arrival.rows;
        for _ in 0..8 {
            assert!(arrival
                .step(&mut |_, _, _| panic!("a write"))
                .expect("steady"));
        }
        assert_eq!(arrival.rows, rows, "a steady step decodes nothing");
        assert_eq!(
            arrival.visits,
            checked_once(n),
            "each record's data is checked once"
        );
    }
}

/// Under a bound of one row, a record's data is checked once whatever the steps
/// it takes: at 4 and 32 pictures, a palette picture among them.
#[test]
fn a_records_data_is_checked_once_whatever_its_steps() {
    for n in [4, 32] {
        let (_, arrival, held) = arrived(n, 1, None).expect("arrives");
        assert!(held);
        assert_eq!(arrival.visits, checked_once(n), "{n} pictures");
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_record_checked_each_step_is_refused_by_its_visits() {
    let (_, arrival, _) = arrived(4, 1, Some(ReadSeed::CheckedEachStep)).expect("arrives");
    assert!(arrival.visits > checked_once(4), "{}", arrival.visits);
}

/// Bytes refused before they are written: each with its code, and a shelf
/// that has not arrived.
#[test]
fn hostile_records_are_refused_with_their_codes() {
    let (_, records) = pictures(2);
    let (good, other) = (&records[0].1, &records[1].1);
    let mut truncated = good.clone();
    truncated.truncate(good.len() - 9);
    let mut version = good.clone();
    version[5] = 1;
    let cases: [(&str, Vec<u8>, bool, Refused); 4] = [
        (
            "another record's bytes",
            other.clone(),
            false,
            Refused::Digest,
        ),
        (
            "truncated in transport",
            truncated.clone(),
            false,
            Refused::Digest,
        ),
        ("truncated as named", truncated, true, Refused::Length),
        ("another version", version, true, Refused::Version),
    ];
    for (name, bytes, named, refused) in cases {
        let (catalogue, _) = pictures(2);
        let digest = [records[0].0, hash(&bytes)][usize::from(named)];
        let catalogue = rename(catalogue, records[0].0, digest);
        let shelf = Shelf::default();
        let mut arrival = Arrival::begin(&shelf, catalogue, 4096).expect("a catalogue");
        let got = arrival.record(digest, bytes);
        assert_eq!(got.map_err(|e| e.0), Err(refused), "{name}");
        assert_eq!(refused.code().len(), 5);
        assert!(
            shelf.find(1000, 0).is_none() && arrival.missing() == Some(1000),
            "{name}"
        );
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_digest_not_checked_takes_another_records_bytes() {
    let (_, mut arrival, records) = begun(3, 4096, Some(ReadSeed::DigestUnchecked));
    assert_eq!(arrival.record(records[1].0, records[2].1.clone()), Ok(()));
}

/// A catalogue row's digest replaced, as a bake that wrote `digest` would.
fn rename(mut catalogue: Vec<u8>, from: u64, to: u64) -> Vec<u8> {
    let at = (0..catalogue.len() - 8).find(|&i| catalogue[i..i + 8] == from.to_le_bytes());
    let at = at.expect("the digest is in the catalogue");
    catalogue[at..at + 8].copy_from_slice(&to.to_le_bytes());
    catalogue
}

#[test]
fn a_record_that_does_not_arrive_is_named_and_nothing_arrives() {
    let (shelf, mut arrival, records) = begun(3, 4096, None);
    let (digest, bytes) = records[1].clone();
    arrival.record(digest, bytes).expect("the second record");
    let mut layers = Layers(vec![vec![0; (SIDE * SIDE * 4) as usize]; 3], vec![0]);
    let done = arrival.step(&mut |t, r, b| layers.write(t, r, b));
    assert_eq!(done, Ok(false), "the first record has not come");
    assert_eq!((arrival.missing(), layers.1[0]), (Some(1000), 0));
    assert!(shelf.find(1001, 0).is_none());
}

/// Two rows that name one record, the second as `second` changes it, in a
/// layer of 48 pixels: the first a grid at the origin, the second at `[24, 0]`
/// with the record's named rectangles moved there (`moved`, changed by `rects`).
fn shared(
    second: impl Fn(Entry) -> Entry,
    rects: impl Fn(Vec<Rect>) -> Vec<Rect>,
) -> (Arrival, Result<(), (Refused, u64)>) {
    let named = [[0, 0, 12, 24], [12, 0, 12, 24]].map(|[x, y, w, h]| Rect {
        name: 5 + u64::from(x),
        x,
        y,
        w,
        h,
        pivot: [3, -2],
    });
    let cut = Cut::Rects(&named);
    let bytes = record::write_picture([SIDE; 2], Sampling::Nearest, 0, cut, &pixels(1));
    let (digest, len) = (hash(&bytes), bytes.len() as u32);
    let first = Entry {
        handle: 1000,
        digest,
        group: START,
        bytes: len,
        kind: Kind::Picture,
        place: Place::Nearest,
        sampling: Sampling::Nearest,
        border: 0,
        layer: 0,
        origin: [0, 0],
        size: [SIDE; 2],
        cells: Cells::Rects { first: 0, count: 2 },
        keepers: 0,
    };
    let moved = named.map(|r| Rect { x: r.x + 24, ..r });
    let at = Entry {
        handle: 1001,
        origin: [24, 0],
        cells: Cells::Rects { first: 2, count: 2 },
        ..first
    };
    let table = rects([named, moved].concat());
    let catalogue = catalogue::write(48, [1, 0], &[first, second(at)], &table);
    let shelf = Shelf::default();
    let mut arrival = Arrival::begin(&shelf, catalogue, 1 << 20).expect("a catalogue");
    let given = arrival.record(digest, bytes);
    (arrival, given)
}

/// A record agrees with every row that names it in its bytes, its border, its
/// cut and each rectangle with its pivot, the record's moved by the row's
/// origin; one that disagrees is refused with that row's handle, and no row
/// takes the record.
#[test]
fn a_record_unlike_a_row_that_names_it_is_refused_with_that_rows_handle() {
    let (same, given) = shared(|e| e, |r| r);
    assert_eq!((given, same.missing()), (Ok(()), None), "both rows take it");
    let longer = |e: Entry| Entry {
        bytes: e.bytes + 1,
        ..e
    };
    let bordered = |e: Entry| Entry { border: 1, ..e };
    let gridded = |e: Entry| Entry {
        cells: Cells::Grid([2, 1]),
        ..e
    };
    let same_row = |e| e;
    let same_rects = |r| r;
    let narrower = |mut r: Vec<Rect>| {
        r[3].w -= 1;
        r
    };
    let pivoted = |mut r: Vec<Rect>| {
        r[2].pivot = [0, 0];
        r
    };
    let swapped = |r: Vec<Rect>| [&r[..2], &[r[3], r[2]]].concat();
    let unnamed = |r: Vec<Rect>| r[..2].to_vec();
    type Row<'a> = &'a dyn Fn(Entry) -> Entry;
    type Table<'a> = &'a dyn Fn(Vec<Rect>) -> Vec<Rect>;
    let cases: [(&str, Row, Table); 6] = [
        ("its bytes", &longer, &same_rects),
        ("its border", &bordered, &same_rects),
        ("a grid for its named rectangles", &gridded, &unnamed),
        ("a rectangle a pixel narrower", &same_row, &narrower),
        ("another pivot", &same_row, &pivoted),
        ("the rectangles in another order", &same_row, &swapped),
    ];
    for (name, row, rects) in cases {
        let (arrival, refused) = shared(row, rects);
        assert_eq!(refused, Err((Refused::Unlike, 1001)), "{name}");
        assert_eq!(arrival.missing(), Some(1000), "{name}: no row takes it");
    }
}
