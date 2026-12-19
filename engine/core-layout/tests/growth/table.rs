//! A cell's verdict, the table written out, and its comparison with the one recorded.
use super::envelopes;
use super::worlds::Axis;
use super::{Call, BOUND};
use std::collections::BTreeMap;
use std::fmt::Write;

/// What one world at one size reads of one call: its own longest run and the script
/// that held it, and the longest run of that script up to and including the call, with
/// the call that run is.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub own: u64,
    pub script: &'static str,
    /// For a poll, the frame its longest run stepped.
    pub detail: &'static str,
    pub sweep: u64,
    pub dearest: Call,
    /// The three passes' readings of the bracket its own run is, and of the bracket
    /// its sweep is.
    pub raw: [[u64; 3]; 2],
}

/// How a growing reading grows: instructions for each unit of the size, and the size
/// at which the line through the two readings passes the bound. That size is
/// `measured` where it lies between the two sizes read, `extrapolated` where it is
/// past the larger, and `extrapolated below` where the smaller size reads past the
/// bound already and the size is taken back along the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    pub slope: f64,
    pub crossing: u64,
    pub how: &'static str,
}

/// A reading grows when at four times a size it is more than one and a half times
/// what it is at the size. The crossing is rounded down, toward the smaller input.
pub fn growth(n: usize, small: u64, large: u64) -> Option<Growth> {
    if 2 * large <= 3 * small {
        return None;
    }
    let slope = (large - small) as f64 / (3 * n) as f64;
    let past = (BOUND as f64 - small as f64) / slope;
    let how = match (small > BOUND, large > BOUND) {
        (true, _) => "extrapolated below",
        (false, true) => "measured",
        (false, false) => "extrapolated",
    };
    Some(Growth {
        slope,
        crossing: (n as f64 + past).max(1.).floor() as u64,
        how,
    })
}

#[derive(Debug)]
pub struct Cell {
    pub call: Call,
    pub axis: &'static str,
    pub unit: &'static str,
    pub n: usize,
    /// At the size and at four times it; or why the call is not made in this world.
    pub readings: Result<(Reading, Reading), String>,
    /// Of the call's own run where that grows, and otherwise of its sweep.
    pub growth: Option<Growth>,
    own: bool,
    /// The size the apps reach along this axis, and the call's own longest run there:
    /// read, where that size is under the two the growth is read at.
    pub apps: Option<(u64, u64)>,
    /// The three passes' readings of that run.
    pub apps_raw: Option<[u64; 3]>,
}

impl Cell {
    pub fn new(call: Call, axis: &Axis, readings: Result<(&Reading, &Reading), String>) -> Self {
        let readings = readings.map(|(small, large)| (*small, *large));
        let grows = |of: fn(&Reading) -> u64| {
            let (small, large) = readings.as_ref().ok()?;
            growth(axis.n, of(small), of(large))
        };
        let (own, sweep) = (grows(|r| r.own), grows(|r| r.sweep));
        Cell {
            call,
            axis: axis.name,
            unit: axis.unit,
            n: axis.n,
            readings,
            growth: own.or(sweep),
            own: own.is_some(),
            apps: None,
            apps_raw: None,
        }
    }
    /// The three passes' readings of each bracket the cell is read at: what a reading
    /// that differs from the record is the middle of.
    pub fn raw(&self) -> String {
        let mut out = String::new();
        if let Ok((small, large)) = &self.readings {
            let _ = write!(
                out,
                "own at N {:?}, own at 4N {:?}, sweep at N {:?}, sweep at 4N {:?}",
                small.raw[0], large.raw[0], small.raw[1], large.raw[1]
            );
        }
        if let Some(raw) = self.apps_raw {
            let _ = write!(out, ", own at the apps' size {raw:?}");
        }
        out
    }
    /// `GROWS`: the call's own longest run grows. `lead`: its own does not, and the
    /// longest run of the sweep that leads to it does. `flat`: neither. `n/a`: no
    /// script makes the call in this world.
    pub fn verdict(&self) -> &'static str {
        match (&self.readings, self.growth) {
            (Err(_), _) => "n/a",
            (_, None) => "flat",
            (_, Some(_)) if self.own => "GROWS",
            _ => "lead",
        }
    }
    /// The call whose run grows: the cell's own, or the dearest of its sweep.
    fn grower(&self) -> Call {
        match &self.readings {
            Ok((_, large)) if !self.own => large.dearest,
            _ => self.call,
        }
    }
    /// The reading the growth is of, at a size, along the line through the two read.
    fn projected(&self, size: u64) -> Option<u64> {
        let (small, _) = self.readings.as_ref().ok()?;
        let from = if self.own { small.own } else { small.sweep };
        let past = size as f64 - self.n as f64;
        Some((from as f64 + self.growth?.slope * past).max(0.) as u64)
    }
}

/// Where the loop of a growing run is, by the call that grows and the world it grows
/// in: a line is the call, the prefixes of the axes' names (`*` for any) and the site,
/// and the first line that matches is the cell's. The instrument reads calls, not
/// lines: a site is where a reading of the code puts the loop that the call, the world
/// and the frame stepped point at.
const SITES: &str = "\
step with a large budget | * | layout/api/src/job.rs:1174
commit_txn with a large budget | * | layout/api/src/incremental/rollback.rs:28
rollback_txn with a large budget | * | layout/api/src/incremental/rollback.rs:105
LayoutReleases::step with a large budget | * | layout/api/src/retirement.rs:75
core driver: commit_step with a large budget | * | engine/core-layout/src/lib.rs:271
core driver: rollback_step with a large budget | * | engine/core-layout/src/lib.rs:311
paint_order | * | layout/api/src/paint.rs:54
sticky_constraints | * | layout/api/src/sticky.rs:104
state_text | * | layout/api/src/incremental/state.rs:22
intern_calc | calc | layout/api/src/incremental.rs:357
write | queued | layout/api/src/job.rs:1040
write | column-c | layout/api/src/fragment.rs:997
start | column-c | layout/api/src/fragment.rs:997
write | depth refusal:u | layout/api/src/style.rs:1118
start | refusal | layout/api/src/style/admission.rs:192
LayoutCheckpoints::poll | refusal | layout/api/src/style/admission.rs:192
txn_remove_begin | depth refusal:u | layout/api/src/style/undo.rs:237
txn_remove_step | depth refusal:u | layout/api/src/incremental.rs:929
txn_reparent | depth refusal:u | layout/api/src/style.rs:1329
txn_remove_begin | * | layout/api/src/style/order.rs:90
txn_reparent | * | layout/api/src/style/order.rs:90
rollback_txn | grid-t | layout/api/src/style.rs:614
rollback_txn | depth refusal:u | layout/api/src/style.rs:1148
rollback_txn | * | layout/api/src/style/order.rs:90
commit_txn | grid-t | layout/api/src/incremental.rs:59
txn_set_style | grid-t | layout/api/src/style.rs:614
txn_set_shared_style | grid-t | layout/api/src/style.rs:614
txn_set_text | held sparse | layout/api/src/pages.rs:486
txn_set_text | * | layout/api/src/incremental.rs:782
txn_set_style | held sparse | layout/api/src/pages.rs:486
txn_set_shared_style | held sparse | layout/api/src/pages.rs:486
txn_set_leaf | held sparse | layout/api/src/pages.rs:486
mark_dirty | held sparse | layout/api/src/pages.rs:486
txn_set_style | * | layout/api/src/style/undo.rs:668
txn_set_shared_style | * | layout/api/src/style/undo.rs:668
txn_set_leaf | * | layout/api/src/style/undo.rs:668
txn_insert | inserted | layout/api/src/style/undo.rs:330
txn_insert_shared | inserted | layout/api/src/style/undo.rs:330
drop of a revalidation | held | layout/api/src/incremental/revalidate.rs:39
LayoutCheckpoints::poll | roots | layout/api/src/incremental/revalidate.rs:113
LayoutCheckpoints::poll | sparse | layout/api/src/pages.rs:486
step | chars:directional | text/engine/src/items.rs:195
LayoutCheckpoints::poll | chars:directional | text/engine/src/items.rs:195
step | column-p | layout/columns/src/lib.rs:1061
LayoutCheckpoints::poll | column-p | layout/columns/src/lib.rs:1061
drain_releases | column-p | layout/columns/src/lib.rs:1154
step | column-c | layout/api/src/fragment.rs:935
LayoutReleases::step | column | layout/api/src/retirement.rs:88
step | chars:collapsed | text/engine/src/whitespace.rs:196
LayoutCheckpoints::poll | chars:collapsed | text/engine/src/whitespace.rs:196
step | chars:only | layout/api/src/style.rs:883
LayoutCheckpoints::poll | chars:only | layout/api/src/style.rs:883
step after a failed reply | * | layout/block/src/shaper.rs:135
drain_releases | chars shaping fonts | layout/api/src/job.rs:486
step | chars:long chars:closing shaping | layout/api/src/job.rs:486
LayoutReleases::step | fonts | layout/api/src/job.rs:486
step | fallback | layout/block/src/shaper.rs:461
LayoutCheckpoints::poll | fallback | layout/block/src/shaper.rs:461
step | floats | layout/block/src/lib.rs:663
core driver: unmount | children:of | engine/core-layout/src/unmount.rs:70
core driver: unmount | depth | layout/api/src/incremental.rs:929
core driver: unmount | roots | engine/core-layout/src/unmount.rs:53
core driver: unmount | * | layout/api/src/style/order.rs:90
core driver: place_before | * | layout/api/src/style/order.rs:90
core driver: set_text | held | engine/core-layout/src/lib.rs:672
core driver: set_text | chars lines | engine/core-layout/src/lib.rs:1172
core driver: set_kind | * | engine/core-layout/src/lib.rs:1207
core driver: mount | chars lines | engine/core-layout/src/lib.rs:926
core driver: drop of a flush | held | engine/core-layout/src/flush.rs:176
core driver: poll of a flush | chars lines shaping | engine/core/src/layout_seam.rs:234
core driver: mount | depth | layout/api/src/incremental/children.rs:579
core driver: mount | * | engine/core-layout/src/lib.rs:994
";

/// The lines of `SITES`: a call's name, the worlds and the site.
fn sites() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    SITES.lines().map(|line| {
        let mut fields = line.split(" | ");
        let mut field = || fields.next().expect("a call, its worlds and a site");
        (field(), field(), field())
    })
}

fn site(call: Call, axis: &str) -> &'static str {
    let named = |worlds: &str| {
        let mut worlds = worlds.split(' ');
        worlds.any(|world| world == "*" || axis.starts_with(world))
    };
    let of = |call: Call| sites().find(|(c, worlds, _)| *c == call.name() && named(worlds));
    // A call that is another way of making one is at that call's sites.
    let found = of(call).or_else(|| call.like().and_then(of));
    found.map_or("-", |s| s.2)
}

const HEADER: &str = "# verdict\tcall\taxis\tunit\tN\town at N\town at 4N\tsweep at N\t\
                      sweep at 4N\tslope\tcrosses at\thow\twhere\tsite\tthe apps' size\t\
                      own at the apps' size\n";

/// What the property's envelope holds, a line a site (`1186/bounded-runs`): each site
/// of a cell whose own run grows, with the smallest size at which a cell of it crosses
/// the bound inside the envelope, and where none does, the smallest at all. A site is
/// `inside` when a call of the job interface or of the core's driver, offered one unit
/// of budget where it takes one, crosses there inside the envelope, and the property
/// fails by it; `offered` when only a call offered a large budget does, which the
/// property does not bound and the matrix reads; `read` when the call is one of the
/// three reads of an accepted layout, which are no calls on a job; `columns` when it
/// is in column cutting, which the property leaves out; and `beyond` when its cells
/// cross only past the envelope, which is a limit. A growing cell no site is named for
/// has a line of its own. The last line counts each kind: the sites inside, the cells
/// inside with no site, the reads, the column sites, the sites beyond and the sites
/// and cells a large budget alone crosses.
fn sites_of(cells: &[Cell]) -> String {
    // The site, or the cell where it has none; then where a cell of it crosses (2,
    // inside and offered a unit; 1, inside; 0, past the envelope), the smallest such
    // crossing, and that cell.
    let mut found: BTreeMap<(&str, Option<(Call, &str)>), (u8, u64, &Cell)> = BTreeMap::new();
    for c in cells.iter().filter(|c| c.own) {
        let Some(crossing) = c.growth.map(|g| g.crossing) else {
            continue;
        };
        let cap = envelopes::limit(c.axis, envelopes::PRODUCT);
        let inside = match cap.is_some_and(|cap| crossing <= cap) {
            true => 1 + u8::from(!c.call.whole()),
            false => 0,
        };
        let site = site(c.call, c.axis);
        let key = (site, (site == "-").then_some((c.call, c.axis)));
        let entry = found.entry(key).or_insert((inside, crossing, c));
        if (inside, std::cmp::Reverse(crossing)) > (entry.0, std::cmp::Reverse(entry.1)) {
            *entry = (inside, crossing, c);
        }
    }
    let kind = |site: &str, (inside, _, c): &(u8, u64, &Cell)| match c.call {
        _ if *inside == 0 => "beyond",
        Call::PaintOrder | Call::Sticky | Call::StateText => "read",
        _ if site.starts_with("layout/columns/") => "columns",
        _ if *inside == 1 => "offered",
        _ => "inside",
    };
    let lines = found.iter();
    let lines = lines.map(|(key, at)| (kind(key.0, at), at.1, key.0, at.2));
    let mut lines: Vec<_> = lines.collect();
    lines.sort_by_key(|&(kind, crossing, site, c)| (kind, crossing, site, c.call, c.axis));
    let mut out = String::new();
    for (kind, crossing, site, c) in &lines {
        let call = c.call.name();
        let _ = writeln!(
            out,
            "site\t{kind}\t{site}\t{crossing}\t{call}\t{}\t{}",
            c.axis, c.unit
        );
    }
    let count = |of: &str, placed: bool| {
        let counted = lines.iter().filter(|l| l.0 == of && (l.2 != "-") == placed);
        counted.count()
    };
    let _ = writeln!(
        out,
        "sites\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        envelopes::NAMES[envelopes::PRODUCT],
        count("inside", true),
        count("inside", false),
        count("read", true),
        count("columns", true),
        count("beyond", true) + count("beyond", false),
        count("offered", true) + count("offered", false),
    );
    out
}

/// The table: the growing cells by the size at which they cross, smallest first, then
/// the flat ones and those that do not apply; a line for each envelope; and the sites
/// of the property's envelope.
pub fn write(cells: &mut [Cell]) -> String {
    cells.sort_by_key(|c| {
        let rank = match c.verdict() {
            "n/a" => 2,
            "flat" => 1,
            _ => 0,
        };
        let crossing = c.growth.map_or(0, |g| g.crossing);
        (rank, crossing, !c.own, c.call, c.axis)
    });
    let mut out = HEADER.to_string();
    for c in cells.iter() {
        let _ = write!(
            out,
            "{}\t{}\t{}\t{}\t",
            c.verdict(),
            c.call.name(),
            c.axis,
            c.unit
        );
        let apps = match c.apps {
            Some((size, read)) => format!("{size}\t{read}"),
            None => "-\t-".to_string(),
        };
        match &c.readings {
            Err(why) => {
                let _ = writeln!(out, "-\t-\t-\t-\t-\t-\t-\t-\t{why}\t-\t{apps}");
            }
            Ok((small, large)) => {
                let _ = write!(
                    out,
                    "{}\t{}\t{}\t{}\t{}\t",
                    c.n, small.own, large.own, small.sweep, large.sweep
                );
                let place = match (c.verdict(), large.detail) {
                    ("lead", _) => format!("in the sweep: {}", large.dearest.name()),
                    (_, "") => large.script.to_string(),
                    (_, frame) => format!("{}: {frame}", large.script),
                };
                let _ = match c.growth {
                    None => writeln!(out, "-\t-\t-\t{place}\t-\t{apps}"),
                    Some(g) => writeln!(
                        out,
                        "{:.2}\t{}\t{}\t{place}\t{}\t{apps}",
                        g.slope,
                        g.crossing,
                        g.how,
                        site(c.grower(), c.axis)
                    ),
                };
            }
        }
    }
    for (envelope, name) in envelopes::NAMES.iter().enumerate() {
        // The apps' sizes are under the sizes the growth is read at, and are read
        // themselves: a cell is inside that envelope when its reading there is past
        // the bound, and the dearest reading is the dearest read there.
        let read = envelope == envelopes::APPS;
        let limit = |c: &Cell| envelopes::limit(c.axis, envelope);
        let inside = |c: &&Cell| match read {
            true => c.apps.is_some_and(|(_, run)| run > BOUND),
            false => c.growth.zip(limit(c)).is_some_and(|(g, l)| g.crossing <= l),
        };
        let crossing: Vec<&Cell> = cells.iter().filter(inside).collect();
        let own = |c: &&Cell| read || c.own;
        let own: Vec<&Cell> = crossing.iter().copied().filter(own).collect();
        let reading = |c: &Cell| match read {
            true => c.apps.map(|(_, run)| run),
            false => c.projected(limit(c)?),
        };
        let dearest = match read {
            true => cells.iter().max_by_key(|c| reading(c)),
            false => own.iter().copied().max_by_key(|c| reading(c)),
        };
        let dearest = dearest.and_then(|c| {
            let (at, run) = (limit(c)?, reading(c)?);
            let cell = format!("{} in {}", c.call.name(), c.axis);
            Some(format!("{run}\t{cell} at {at} {}", c.unit))
        });
        let dearest = dearest.unwrap_or("-\t-".to_string());
        let _ = writeln!(
            out,
            "envelope\t{name}\t{}\t{}\t{dearest}",
            crossing.len(),
            own.len()
        );
        for c in own {
            let at = match read {
                true => c.apps.unwrap().0,
                false => c.growth.unwrap().crossing,
            };
            let _ = writeln!(out, "crosses\t{name}\t{}\t{}\t{at}", c.call.name(), c.axis);
        }
    }
    out + &sites_of(cells)
}

/// The record's tolerance: two readings of one call are within a twentieth of the
/// larger and 4,096 instructions of each other. A bracket holds the counter's own
/// instructions with the call's, about 9,200 of them in the kernel, and they move by
/// some hundreds from pass to pass and run to run, and by more where the kernel does
/// other work between the two records: `start`, about 14,000, reads 13,551 to 16,358,
/// under one hash seed as under another, as the calls that touch no table do. That is
/// not what the property bounds, at 1,000,000, so the record holds a reading read
/// again to the one recorded by this measure.
pub fn near(a: u64, b: u64) -> bool {
    a.abs_diff(b) <= a.max(b) / 20 + 4_096
}

/// The verdict a cell's four readings give: its own run's growth, else its sweep's.
fn follows(n: usize, read: [u64; 4]) -> &'static str {
    match (growth(n, read[0], read[1]), growth(n, read[2], read[3])) {
        (Some(_), _) => "GROWS",
        (None, Some(_)) => "lead",
        (None, None) => "flat",
    }
}

/// One line for each cell of `read` that differs from `recorded`: a cell that one
/// table has and the other lacks, a cell that applies in one and not the other, and
/// a reading that moved past the tolerance (at either size, or at the apps'). A
/// verdict is what its readings give, so one that changes while every reading holds
/// is a cell at the edge of one and a half times and no difference; an envelope's
/// count differs when it moved by more than there are such cells. A recorded verdict
/// that its own readings do not give is a record written by hand, and differs. A
/// site differs when it is of another kind than recorded, comes or goes: the size at
/// which it crosses moves with its readings and is not compared.
pub fn differences(read: &str, recorded: &str) -> Vec<String> {
    let fields = |text: &'_ str| {
        let lines = text.lines().filter(|l| !l.starts_with('#'));
        let fields = lines.map(|l| l.split('\t').map(str::to_string).collect::<Vec<_>>());
        fields.collect::<Vec<_>>()
    };
    let rows = |text: &'_ str| -> BTreeMap<String, Vec<String>> {
        let rows = fields(text).into_iter();
        let rows = rows.filter(|f| f.len() >= 4 && !["crosses", "site", "sites"].contains(&&*f[0]));
        rows.map(|f| match f[0].as_str() {
            "envelope" => (format!("envelope {}", f[1]), f),
            _ => (format!("{} in {}", f[1], f[2]), f),
        })
        .collect()
    };
    // A site's kind, by the site, or by its cell where it has none.
    let sites = |text: &'_ str| -> BTreeMap<String, String> {
        let sites = fields(text).into_iter().filter(|f| f[0] == "site");
        sites
            .map(|f| match f[2].as_str() {
                "-" => (format!("{} in {}, no site", f[4], f[5]), f[1].clone()),
                site => (site.to_string(), f[1].clone()),
            })
            .collect()
    };
    let number = |f: &[String], column: usize| f.get(column)?.parse::<u64>().ok();
    let (read_sites, recorded_sites) = (sites(read), sites(recorded));
    let (read, recorded) = (rows(read), rows(recorded));
    // The cells at the edge, and the sites a growing cell at the edge brings or takes.
    let (mut found, mut edge, mut excused) = (vec![], 0, vec![]);
    let cells = |rows: &BTreeMap<String, Vec<String>>| {
        let cells = rows.iter().filter(|(_, f)| f[0] != "envelope");
        cells
            .map(|(k, f)| (k.clone(), f.clone()))
            .collect::<Vec<_>>()
    };
    for (key, then) in cells(&recorded) {
        let readings = [5, 6, 7, 8].map(|column| number(&then, column));
        if let (Some(n), [Some(a), Some(b), Some(c), Some(d)]) = (number(&then, 4), readings) {
            let given = follows(n as usize, [a, b, c, d]);
            if given != then[0] {
                let recorded = &then[0];
                found.push(format!(
                    "{key}: recorded {recorded}, and its readings give {given}"
                ));
            }
        }
    }
    for (key, now) in cells(&read) {
        let Some(then) = recorded.get(&key) else {
            found.push(format!("{key}: not in the record ({})", now[0]));
            continue;
        };
        if (now[0] == "n/a") != (then[0] == "n/a") {
            found.push(format!("{key}: {} was {}", now[0], then[0]));
            continue;
        }
        let before = found.len();
        for column in (5..9).chain([15]) {
            if let (Some(a), Some(b)) = (number(&now, column), number(then, column)) {
                if !near(a, b) {
                    found.push(format!("{key}: column {column} reads {a}, recorded {b}"));
                }
            }
        }
        if now[0] != then[0] && found.len() == before {
            edge += 1;
            let grew = [&now, then].into_iter().find(|f| f[0] == "GROWS");
            excused.extend(grew.map(|f| match f[13].as_str() {
                "-" => format!("{} in {}, no site", f[1], f[2]),
                site => site.to_string(),
            }));
        }
    }
    for (key, now) in read.iter().filter(|(_, f)| f[0] == "envelope") {
        let Some(then) = recorded.get(key) else {
            found.push(format!("{key}: not in the record"));
            continue;
        };
        for column in 2..4 {
            let (a, b) = (number(now, column), number(then, column));
            if a.zip(b).is_none_or(|(a, b)| a.abs_diff(b) > edge) {
                let (a, b) = (&now[column], &then[column]);
                found.push(format!("{key}: counts {a}, recorded {b}"));
            }
        }
    }
    let gone = recorded.keys().filter(|key| !read.contains_key(*key));
    found.extend(gone.map(|key| format!("{key}: recorded and not read")));
    found.extend(site_differences(&read_sites, &recorded_sites, &excused));
    found
}

/// One line for each site whose kind in `read` is not its kind in `recorded`, but for
/// the `excused`: the sites of cells that grow in one table and not the other with
/// readings that hold.
fn site_differences(
    read: &BTreeMap<String, String>,
    recorded: &BTreeMap<String, String>,
    excused: &[String],
) -> Vec<String> {
    let none = "no site of a growing cell".to_string();
    let keys = read
        .keys()
        .chain(recorded.keys().filter(|key| !read.contains_key(*key)));
    let differing = keys.filter(|key| read.get(*key) != recorded.get(*key));
    let differing = differing.filter(|key| !excused.contains(key));
    differing
        .map(|key| {
            let (now, then) = (
                read.get(key).unwrap_or(&none),
                recorded.get(key).unwrap_or(&none),
            );
            format!("site {key}: {now}, recorded {then}")
        })
        .collect()
}

#[test]
fn a_reading_grows_past_one_and_a_half_times_and_crosses_where_the_two_readings_put_it() {
    assert_eq!(growth(1_000, 1_000, 1_500), None);
    let barely = growth(1_000, 1_000, 1_501).unwrap();
    assert_eq!(barely.how, "extrapolated");
    assert!(barely.crossing > 5_000_000, "{barely:?}");
    // 100 instructions a unit from 100,000 at 1,000 units: 900,000 more in 9,000 units.
    let line = growth(1_000, 100_000, 400_000).unwrap();
    let read = (line.slope, line.crossing, line.how);
    assert_eq!(read, (100., 10_000, "extrapolated"));
    // Past the bound between the two readings.
    let between = growth(1_000, 400_000, 1_600_000).unwrap();
    assert_eq!((between.crossing, between.how), (2_500, "measured"));
    // Past it at both: the size is taken back along the line from the smaller.
    let already = growth(1_000, 2_000_000, 8_000_000).unwrap();
    assert_eq!((already.crossing, already.how), (500, "extrapolated below"));
    assert_eq!(growth(10, 5_000_000, 20_000_000).unwrap().crossing, 2);
    // The crossing is rounded toward the smaller input.
    assert_eq!(growth(1, 0, 3_000_001).unwrap().crossing, 1);
}

/// Every line of the sites names a call of the table, and a cell takes the first line
/// that names its call and its world.
#[test]
fn every_site_names_a_call() {
    for (call, worlds, site) in sites() {
        let named = Call::ALL.iter().any(|c| c.name() == call);
        assert!(named && !worlds.is_empty(), "{call} | {worlds} | {site}");
        assert!(site.contains(".rs:"), "{site}");
    }
    assert_eq!(
        site(Call::Start, "refusal:end-of-a-wide-level"),
        "layout/api/src/style/admission.rs:192"
    );
    assert_eq!(
        site(Call::Reparent, "depth"),
        "layout/api/src/style.rs:1329"
    );
    assert_eq!(
        site(Call::Reparent, "children:first"),
        "layout/api/src/style/order.rs:90"
    );
    assert_eq!(site(Call::Cancel, "depth"), "-");
    // A world is named by its whole prefix: the paragraph of one script is not the one
    // of only white space.
    let blank = "layout/api/src/style.rs:883";
    assert_eq!(site(Call::Step, "chars:only-whitespace"), blank);
    assert_eq!(site(Call::RevalidatePoll, "chars:only-whitespace"), blank);
    // A paragraph of one script holds no bracket, and no cell of it is the itemizer's
    // search for one; and a refusal under a chain is the walk that finds the refused
    // box, in the poll that asks the root as in `start`.
    assert_eq!(site(Call::Step, "chars:one-script"), "-");
    let refusal = "layout/api/src/style/admission.rs:192";
    let deep = "refusal:under-a-deep-chain";
    assert_eq!(site(Call::RevalidatePoll, deep), refusal);
    assert_eq!(site(Call::Start, deep), refusal);
    // A call that takes every charge it is offered is at its own loop, in any world;
    // a poll that takes one charge whatever it is offered, the call that ends a
    // revalidation and a release after a cancellation at its peak are at the sites of
    // the calls they are.
    let whole = "layout/api/src/job.rs:1174";
    assert_eq!(site(Call::StepWhole, "children:first"), whole);
    assert_eq!(site(Call::RevalidatePollWhole, deep), refusal);
    assert_eq!(site(Call::RevalidateLast, deep), refusal);
    assert_eq!(site(Call::StepLast, "chars:only-whitespace"), blank);
    let released = "layout/api/src/job.rs:486";
    assert_eq!(site(Call::ReleasePeak, "chars:long-word"), released);
    assert_eq!(site(Call::CancelPeak, "chars:long-word"), "-");

    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (call, axis, statement) in [
        (
            Call::Step,
            "chars:only-whitespace",
            "let end = (self.offset + TEXT_PART_BYTES).min(text.len());",
        ),
        (Call::Write, "depth", "n.epoch = turn;"),
        (
            Call::Rollback,
            "depth",
            "n.deps.replace(walk.old, walk.new);",
        ),
        (Call::RemoveBegin, "depth", "n.deps.replace(old, new);"),
        (Call::Reparent, "depth", "while let Some(a) = ancestor {"),
        (
            Call::Insert,
            "inserted-boxes",
            "self.slots.push((0, None));",
        ),
        (Call::SetStyle, "depth", "text: n.text.clone(),"),
        (
            Call::CoreMount,
            "chars:only-whitespace",
            "TextEdit::poll(&mut self.text_edit, \"mount\", id, text, None, grid)?",
        ),
    ] {
        let citation = site(call, axis);
        let (path, line) = citation.rsplit_once(':').expect("source and line");
        let source = std::fs::read_to_string(repo.join(path)).unwrap();
        let line = line.parse::<usize>().unwrap();
        assert_eq!(
            source.lines().nth(line - 1).map(str::trim),
            Some(statement),
            "{citation}"
        );
    }
}

#[cfg(test)]
fn fixture() -> Vec<Cell> {
    let axis = |name, n| Axis {
        name,
        unit: "children",
        n,
        build: |_| unreachable!(),
    };
    let reading = |own, sweep, dearest| Reading {
        own,
        script: "plain",
        detail: ["", "block.layout"][usize::from(dearest == Call::Step)],
        sweep,
        dearest,
        raw: [[own, own + 4_000, own], [sweep; 3]],
    };
    let cell = |call, axis: &Axis, own: [u64; 2], sweep: [u64; 2], dearest| {
        let small = reading(own[0], sweep[0], dearest);
        let large = reading(own[1], sweep[1], dearest);
        Cell::new(call, axis, Ok((&small, &large)))
    };
    let (wide, deep) = (axis("children:first", 2_000), axis("depth", 500));
    let at_apps = |mut cell: Cell, at: (u64, u64)| {
        (cell.apps, cell.apps_raw) = (Some(at), Some([at.1; 3]));
        cell
    };
    let cells = vec![
        cell(Call::Cancel, &wide, [400, 410], [900, 950], Call::Step),
        cell(
            Call::Step,
            &wide,
            [20_000, 80_000],
            [20_000, 80_000],
            Call::Step,
        ),
        cell(Call::Drop, &wide, [500, 510], [20_000, 80_000], Call::Step),
        cell(
            Call::Start,
            &deep,
            [300_000, 1_200_000],
            [300_000, 1_200_000],
            Call::Start,
        ),
        Cell::new(
            Call::Reply,
            &deep,
            Err("the world posts no shaping batch".into()),
        ),
    ];
    let mut cells = cells.into_iter();
    let mut read = vec![cells.next().unwrap()];
    read.push(at_apps(cells.next().unwrap(), (11, 9_000)));
    read.push(cells.next().unwrap());
    read.push(at_apps(cells.next().unwrap(), (6, 1_000_001)));
    read.extend(cells);
    read
}

#[test]
fn the_table_lists_growing_cells_first_by_crossing_and_marks_what_does_not_apply() {
    let text = write(&mut fixture());
    let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    let order: Vec<_> = lines[1..6].iter().map(|f| (f[0], f[1], f[2])).collect();
    assert_eq!(
        order,
        [
            ("GROWS", "start", "depth"),
            ("GROWS", "step", "children:first"),
            ("lead", "drop of a job", "children:first"),
            ("flat", "cancel", "children:first"),
            ("n/a", "deliver_shaping", "depth"),
        ]
    );
    assert_eq!(lines[1][9..12], ["600.00", "1666", "measured"]);
    assert_eq!(lines[2][9..12], ["10.00", "100000", "extrapolated"]);
    assert_eq!(lines[2][12], "plain: block.layout");
    assert_eq!(lines[3][12], "in the sweep: step");
    assert_eq!(lines[5][12], "the world posts no shaping batch");
    // The deep start crosses inside an envelope that has a depth past 1,666. The apps'
    // envelope counts what is read at their sizes, and names the dearest reading there.
    let envelopes: Vec<_> = lines.iter().filter(|f| f[0] == "envelope").collect();
    assert_eq!(envelopes.len(), envelopes::NAMES.len());
    assert_eq!(envelopes[0][2..4], ["1", "1"], "{text}");
    assert_eq!(envelopes[1][2..4], ["0", "0"], "{text}");
    assert_eq!(
        envelopes[2][2..],
        ["1", "1", "1000001", "start in depth at 6 children"]
    );
    assert_eq!(lines[1][14..], ["6", "1000001"]);
    assert_eq!(lines[2][14..], ["11", "9000"]);
    assert_eq!(lines[3][14..], ["-", "-"]);
    // A cell says the three passes' readings of each bracket it was read at.
    let step = "own at N [20000, 24000, 20000], own at 4N [80000, 84000, 80000], \
                sweep at N [20000, 20000, 20000], sweep at 4N [80000, 80000, 80000], \
                own at the apps' size [9000, 9000, 9000]";
    assert_eq!(fixture()[1].raw(), step);
    assert_eq!(fixture()[4].raw(), "");
}

/// The comparison with the record, seeded: it refuses a reading that moved, a cell
/// that came or went, an envelope's count that changed and a recorded verdict its
/// readings do not give; and takes a table whose readings moved inside the tolerance,
/// a verdict with them where the cell is at the edge.
#[test]
fn a_table_that_differs_from_the_record_is_refused() {
    // The tolerance itself: the two readings `start` gives are one reading, and a
    // short call that moves by more than a twentieth and 4,096 is another.
    assert!(near(13_551, 16_358) && near(16_358, 13_551));
    assert!(near(14_000, 19_048) && !near(14_000, 19_049));
    assert!(near(1_000_000, 1_056_942) && !near(1_000_000, 1_056_944));
    let recorded = write(&mut fixture());
    assert_eq!(differences(&recorded, &recorded), Vec::<String>::new());
    let moved = recorded.replace(
        "\t20000\t80000\t20000\t80000",
        "\t20900\t83900\t20000\t80000",
    );
    assert_ne!(moved, recorded);
    assert_eq!(differences(&moved, &recorded), Vec::<String>::new());
    let seeded = |from: &str, to: &str| {
        let changed = recorded.replace(from, to);
        assert_ne!(changed, recorded, "{from}");
        differences(&changed, &recorded)
    };
    let reading = seeded(
        "\t20000\t80000\t20000\t80000",
        "\t20000\t90000\t20000\t80000",
    );
    assert_eq!(reading.len(), 1, "{reading:?}");
    assert!(
        reading[0].contains("reads 90000, recorded 80000"),
        "{reading:?}"
    );
    let renamed = seeded("lead\tdrop of a job", "lead\tretire");
    assert_eq!(renamed.len(), 2, "{renamed:?}");
    let count = format!("envelope\t{}\t1\t1", envelopes::NAMES[0]);
    let count = seeded(&count, &count.replace("\t1\t1", "\t0\t0"));
    assert_eq!(count.len(), 2, "{count:?}");
    let apps = seeded("\t11\t9000", "\t11\t19000");
    assert_eq!(apps.len(), 1, "{apps:?}");
    let gone = seeded(
        "flat\tcancel\tchildren:first\tchildren\t2000\t400",
        "n/a\tcancel\tchildren:first\tchildren\t-\t-",
    );
    assert_eq!(gone, ["cancel in children:first: n/a was flat"]);
    // A record whose verdict was changed by hand.
    let by_hand = recorded.replace("flat\tcancel", "GROWS\tcancel");
    let refused = differences(&recorded, &by_hand);
    let expected = "cancel in children:first: recorded GROWS, and its readings give flat";
    assert_eq!(refused, [expected]);
}

/// A cell at the edge of one and a half times changes its verdict with readings that
/// hold: that is no difference, and nor is an envelope's count that moves with it.
#[test]
fn a_cell_at_the_edge_changes_its_verdict_with_readings_that_hold() {
    let table = |large: u64| {
        let mut cells = fixture();
        let (small, _) = cells[0].readings.clone().unwrap();
        let grown = Reading {
            own: large,
            sweep: large,
            ..small
        };
        let axis = Axis {
            name: "depth",
            unit: "levels",
            n: 500,
            build: |_| unreachable!(),
        };
        let from = Reading {
            own: 600_000,
            sweep: 600_000,
            ..small
        };
        cells[0] = Cell::new(Call::Cancel, &axis, Ok((&from, &grown)));
        write(&mut cells)
    };
    let (grows, flat) = (table(900_001), table(900_000));
    assert!(grows.contains("GROWS\tcancel\tdepth") && flat.contains("flat\tcancel\tdepth"));
    let count = |text: &str| {
        text.lines()
            .find(|l| l.starts_with("envelope"))
            .unwrap()
            .to_string()
    };
    assert_ne!(count(&grows), count(&flat));
    assert_eq!(differences(&flat, &grows), Vec::<String>::new());
    assert_eq!(differences(&grows, &flat), Vec::<String>::new());
}

/// The sites of the property's envelope, seeded: a site is inside by its smallest
/// crossing under the envelope's size, a read and a column site are named apart, a
/// site whose cells cross only past the envelope is beyond it, and a growing cell no
/// site is named for has a line of its own. The record refuses a site that changes
/// its kind, and one that goes.
#[test]
fn the_sites_inside_the_propertys_envelope_are_counted_and_held_to_the_record() {
    let axis = |name, n| Axis {
        name,
        unit: "units",
        n,
        build: |_| unreachable!(),
    };
    let cell = |call, axis: &Axis, own: [u64; 2]| {
        let reading = |own| Reading {
            own,
            script: "plain",
            detail: "",
            sweep: own,
            dearest: call,
            raw: [[own; 3]; 2],
        };
        Cell::new(call, axis, Ok((&reading(own[0]), &reading(own[1]))))
    };
    let (wide, deep) = (axis("children:first", 2_000), axis("depth", 500));
    let (pieces, spans) = (axis("column-pieces", 500), axis("fonts", 1_000));
    let grows = [400_000, 1_600_000];
    let cells = |wide_rollback: [u64; 2]| {
        vec![
            cell(Call::Rollback, &wide, wide_rollback),
            cell(
                Call::Rollback,
                &axis("children:last", 2_000),
                [20_000, 80_000],
            ),
            cell(Call::PaintOrder, &wide, grows),
            cell(Call::Step, &pieces, grows),
            cell(Call::Start, &deep, [300_000, 1_200_000]),
            cell(Call::Reply, &spans, grows),
            cell(Call::Cancel, &wide, [400, 410]),
        ]
    };
    let text = sites_of(&cells(grows));
    let expected = "\
site\tbeyond\t-\t1666\tstart\tdepth\tunits
site\tcolumns\tlayout/columns/src/lib.rs:1061\t1250\tstep\tcolumn-pieces\tunits
site\tinside\t-\t2500\tdeliver_shaping\tfonts\tunits
site\tinside\tlayout/api/src/style/order.rs:90\t5000\trollback_txn\tchildren:first\tunits
site\tread\tlayout/api/src/paint.rs:54\t5000\tpaint_order\tchildren:first\tunits
sites\tproduct\t1\t1\t1\t1\t1\t0
";
    assert_eq!(text, expected);
    assert_eq!(differences(&text, &text), Vec::<String>::new());
    // The wide rollback read flat: its site is inside by the other cell of it alone, past
    // 65,536 children, which is beyond the envelope.
    let bounded = sites_of(&cells([400_000, 410_000]));
    assert!(bounded.contains("site\tbeyond\tlayout/api/src/style/order.rs:90\t100000\t"));
    assert!(
        bounded.contains("sites\tproduct\t0\t1\t1\t1\t2\t0\n"),
        "{bounded}"
    );
    let moved = differences(&bounded, &text);
    assert_eq!(
        moved,
        ["site layout/api/src/style/order.rs:90: beyond, recorded inside"]
    );
    let gone = text.replace("site\tinside\t-\t2500\tdeliver_shaping\tfonts\tunits\n", "");
    assert_ne!(gone, text);
    assert_eq!(
        differences(&gone, &text),
        ["site deliver_shaping in fonts, no site: no site of a growing cell, recorded inside"]
    );
}

/// The property is of a call offered one unit: a site only a large budget crosses is
/// `offered`, read and not counted, and one a unit crosses is inside however much
/// smaller the size a large budget crosses it at. The record refuses a large-budget
/// crossing written as a site, and a one-unit crossing left out or written as one a
/// large budget alone makes.
#[test]
fn a_site_is_inside_by_a_call_offered_one_unit_and_by_no_other() {
    for call in Call::ALL {
        let named = call.name().ends_with("with a large budget");
        assert_eq!(call.whole(), named, "{}", call.name());
    }
    let axis = |name| Axis {
        name,
        unit: "units",
        n: 2_000,
        build: |_| unreachable!(),
    };
    let cell = |call, name, own: [u64; 2]| {
        let reading = |own| Reading {
            own,
            script: "plain",
            detail: "",
            sweep: own,
            dearest: call,
            raw: [[own; 3]; 2],
        };
        Cell::new(call, &axis(name), Ok((&reading(own[0]), &reading(own[1]))))
    };
    let (dear, cheap) = ([2_000_000, 8_000_000], [400_000, 1_600_000]);
    let cells = |poll: Call| {
        vec![
            cell(Call::StepWhole, "children:first", dear),
            cell(Call::InternLinesWhole, "fonts", dear),
            cell(Call::RevalidatePollWhole, "sparse-keys", dear),
            cell(poll, "sparse-keys", cheap),
            cell(Call::Step, "floats", [400, 1_600]),
        ]
    };
    let text = sites_of(&cells(Call::RevalidatePoll));
    let expected = "\
site\tbeyond\tlayout/block/src/lib.rs:663\t5000000\tstep\tfloats\tunits
site\tinside\tlayout/api/src/pages.rs:486\t5000\tLayoutCheckpoints::poll\tsparse-keys\tunits
site\toffered\t-\t1000\tFragmentArena::poll_lines with a large budget\tfonts\tunits
site\toffered\tlayout/api/src/job.rs:1174\t1000\tstep with a large budget\tchildren:first\tunits
sites\tproduct\t1\t0\t0\t0\t1\t2
";
    assert_eq!(text, expected);
    assert_eq!(differences(&text, &text), Vec::<String>::new());
    let seeded = |from: &str, to: &str| {
        let changed = text.replace(from, to);
        assert_ne!(changed, text, "{from}");
        differences(&changed, &text)
    };
    // A large-budget crossing counted as a site.
    let job = "layout/api/src/job.rs:1174";
    assert_eq!(
        seeded(&format!("offered\t{job}"), &format!("inside\t{job}")),
        [format!("site {job}: inside, recorded offered")]
    );
    // A one-unit crossing left out, and one put down to the large budget beside it.
    let marks = "layout/api/src/pages.rs:486";
    let line = text.lines().find(|l| l.contains(marks)).unwrap();
    assert_eq!(
        seeded(&format!("{line}\n"), ""),
        [format!(
            "site {marks}: no site of a growing cell, recorded inside"
        )]
    );
    let left_out = sites_of(&cells(Call::RevalidatePollWhole));
    assert_eq!(
        differences(&left_out, &text),
        [format!("site {marks}: offered, recorded inside")]
    );
}
