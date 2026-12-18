//! Records (LLP 1183.006 B3): a fixed little-endian header and a body, one record
//! a file. Every count, size and rectangle is checked before a byte of the body is
//! read, so a record that did not come from the bake is refused with a code and
//! never panics.
//!
//! A picture's header, 28 bytes:
//!
//! | at | bytes | what |
//! |---|---|---|
//! | 0 | 4 | [`MAGIC`] |
//! | 4 | 1 | kind: 1 |
//! | 5 | 1 | the kind's version, [`VERSION`] |
//! | 6 | 1 | sampling: 0 nearest, 1 linear |
//! | 7 | 1 | coding: 0 rows as differences, 1 a palette |
//! | 8 | 4 | width |
//! | 12 | 4 | height |
//! | 16 | 1 | rectangles: 0 a uniform grid, 1 named |
//! | 17 | 1 | border, in pixels, around each rectangle |
//! | 18 | 2 | zero |
//! | 20 | 4 | a grid's columns, or the named rectangles' count |
//! | 24 | 4 | a grid's rows, or zero |
//!
//! then each named rectangle in [`RECT`] bytes (its name's hash, x, y, width,
//! height, pivot x and y), then the pixels, `Rgba8Unorm` with straight alpha,
//! row by row from the top, in one of two codings the bake chooses from the
//! pixels alone (B5):
//!
//! - **0, rows as differences**, for a picture of more than 256 colours:
//!   `width × height × 4` bytes, each row its difference from the row above.
//! - **1, a palette**, for a picture of at most 256: a count (u32, 1 to 256),
//!   that many four-byte entries in order of first use, then one index a pixel.
//!   An index past the count refuses the record when it is opened: one pass
//!   over the indices, so a row read of a record that opened is never refused
//!   for its data.
//!
//! A grid's cell `i` is the `i`th in row order, inside its border.
//!
//! A sound's 16-byte header holds [`MAGIC`], kind 2, version, channels (1 or 2),
//! coding (0 raw, 1 [packed](write_packed_sound)), rate and total sample count (both u32).

/// The first four bytes of every record.
pub const MAGIC: [u8; 4] = *b"EXAR";
/// The version of both kinds this reader reads: 2, the first with a palette.
pub const VERSION: u8 = 2;
pub const PICTURE_HEADER: usize = 28;
pub const SOUND_HEADER: usize = 16;
/// The bytes of one named rectangle.
pub const RECT: usize = 32;

/// Why a record or a catalogue is refused. Each has a code and a fix, and none is
/// a sentence built at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Shorter than its header.
    Short,
    /// Not a record's magic number.
    Magic,
    /// Another kind than the one asked for.
    Kind,
    /// Another version than this reader's.
    Version,
    /// A header field this version does not allow.
    Field,
    /// A zero width, height, rate or count.
    Empty,
    /// A size whose product overflows.
    Overflow,
    /// A body that is not the size its header states: truncated, or longer.
    Length,
    /// A grid that does not divide its picture, or whose cells are no larger
    /// than their border.
    Grid,
    /// A rectangle outside its picture, or empty.
    Rect,
    /// A sample count that is not a multiple of the channels.
    Samples,
    /// Catalogue rows not sorted by handle, or a handle twice.
    Order,
    /// A place outside its layer, or a layer outside its pool.
    Place,
    /// A palette of no entries or of more than 256.
    Palette,
    /// A pixel's index past its palette.
    Index,
    /// A record whose bytes do not hash to the digest it was fetched by.
    Digest,
    /// A record that is not the picture its catalogue row places.
    Unlike,
    /// A record a catalogue row names that did not arrive.
    Absent,
    /// A picture's row wider than the bytes arrival writes a step.
    Bound,
    /// A model-picture pool has no encoding supported by this device.
    UnsupportedEncoding,
    /// An animated model's nodes and joints exceed the matrix rows per instance.
    AnimationRows,
}

impl Refused {
    pub const fn code(self) -> &'static str {
        use Refused::*;
        match self {
            Short => "E0820",
            Magic => "E0821",
            Kind => "E0822",
            Version => "E0823",
            Field => "E0824",
            Empty => "E0825",
            Overflow => "E0826",
            Length => "E0827",
            Grid => "E0828",
            Rect => "E0829",
            Samples => "E0830",
            Order => "E0831",
            Place => "E0832",
            Palette => "E0833",
            Index => "E0834",
            Digest => "E0835",
            Unlike => "E0836",
            Absent => "E0837",
            Bound => "E0838",
            UnsupportedEncoding => "E0839",
            AnimationRows => "E0840",
        }
    }

    pub const fn fix(self) -> &'static str {
        use Refused::*;
        match self {
            Version => "bake the assets again with this build's tool",
            Absent => "serve every record the catalogue names beside it, or bake again",
            Bound => "raise the bytes written a frame (`layer_bound`), or use a narrower picture",
            UnsupportedEncoding => {
                "bake an RGBA8 fallback or a compressed variant this device supports"
            }
            AnimationRows => {
                "set `rows` in `animated_models` or `socket_models` to at least `node_count() + joint_count()` for every model"
            }
            _ => "this is not a record the bake wrote; bake the assets again",
        }
    }
}

/// How a picture is sampled, and so which array it is placed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sampling {
    Nearest = 0,
    Linear = 1,
}

/// A rectangle of a picture: its name's hash (zero for a grid's cell), its place
/// and size in pixels, and its pivot from its top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rect {
    pub name: u64,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub pivot: [i32; 2],
}

/// How a picture is cut into rectangles, for a writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut<'a> {
    Grid { cols: u32, rows: u32 },
    Rects(&'a [Rect]),
}

/// A picture record, its header checked.
#[derive(Clone, Copy, Debug)]
pub struct PictureRecord<'a> {
    pub width: u32,
    pub height: u32,
    pub sampling: Sampling,
    pub border: u32,
    /// A grid's columns and rows, or the named rectangles' bytes.
    cut: Result<[u32; 2], &'a [u8]>,
    /// A palette's entries; none for rows as differences.
    palette: &'a [u8],
    /// The coded pixels: four bytes a pixel, or one index a pixel, each
    /// within the palette.
    body: &'a [u8],
}

/// A sound record, its header checked.
#[derive(Clone, Copy, Debug)]
pub struct SoundRecord<'a> {
    pub rate: u32,
    pub channels: u32,
    pub packed: bool,
    samples: &'a [u8],
}

/// A check of a reader broken on purpose, for the test that must refuse it. Only
/// a development build plants one.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadSeed {
    /// Sizes multiplied with wrapping.
    WrappingSize,
    /// Decoded picture extents not checked before buffer arithmetic.
    DecodedSizeUnchecked,
    /// Rectangles taken without a check.
    RectsUnchecked,
    /// A body's size not compared with the header's.
    LengthUnchecked,
    /// A sample count taken whatever the channels.
    ChannelsUnchecked,
    /// The version not compared.
    VersionUnchecked,
    /// Catalogue rows taken in any order.
    OrderUnchecked,
    /// Catalogue places taken without a check.
    PlaceUnchecked,
    /// A palette's count taken whatever it is.
    PaletteUnchecked,
    /// Indices not compared with the palette when the record is opened.
    IndexUnchecked,
    /// Catalogue rows scanned one after another.
    LinearScan,
    /// A record arrives whatever its bytes hash to.
    DigestUnchecked,
    /// A record's rows are written in one step, whatever the bound.
    WrittenWhole,
    /// A record's data checked again at each step of its arrival.
    CheckedEachStep,
    /// A grid's frame found past its last row.
    FrameUnchecked,
    /// A picture a producer keeps as its own written nowhere.
    OwnSkipped,
    /// A producer registering the array another producer on its shelf keeps.
    SecondRegistration,
    /// A picture kept by several producers written into the first alone.
    FirstOwnerOnly,
    /// A picture a producer keeps found as though it were in an array.
    OwnAsArray,
    /// Every picture drawn about its rectangle's pivot: a grid's cell and a
    /// whole picture too.
    PivotEveryPicture,
    /// A glyph picture found from each vertex's own place, not its cell's left
    /// edge.
    GlyphIndexEachVertex,
    /// The placeholder sampled as a sprite of the producer's atlas is.
    PlaceholderSampled,
    /// A picture kept by more producers than its catalogue row says.
    KeepersUnchecked,
    /// A frame warned of before its picture has arrived.
    WarnUnarrived,
    /// Compressed model-picture encodings admitted without checking GPU capabilities.
    CapabilitiesUnchecked,
}

/// The seed a read runs with: none, outside a development build.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Seeded(#[cfg(debug_assertions)] pub(crate) Option<ReadSeed>);

impl Seeded {
    pub(crate) fn has(self, _seed: ReadSeed) -> bool {
        #[cfg(debug_assertions)]
        return self.0 == Some(_seed);
        #[cfg(not(debug_assertions))]
        false
    }
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// A rectangle from its [`RECT`] bytes.
pub(crate) fn rect_from(r: &[u8]) -> Rect {
    let [x, y, w, h, px, py] = [8, 12, 16, 20, 24, 28].map(|at| u32_at(r, at));
    let (name, pivot) = (u64_at(r, 0), [px as i32, py as i32]);
    Rect {
        name,
        x,
        y,
        w,
        h,
        pivot,
    }
}

pub(crate) fn put_rect(out: &mut Vec<u8>, r: &Rect) {
    out.extend(r.name.to_le_bytes());
    for v in [r.x, r.y, r.w, r.h, r.pivot[0] as u32, r.pivot[1] as u32] {
        out.extend(v.to_le_bytes());
    }
}

/// Cell `i` of a grid of `cells` over `size` pixels at `origin`, inside `border`;
/// its pivot is its centre. None where the grid does not fit, as in an entry a
/// reader did not check.
pub(crate) fn cell(
    size: [u32; 2],
    cells: [u32; 2],
    border: u32,
    origin: [u32; 2],
    i: u32,
) -> Option<Rect> {
    let [cols, rows] = cells;
    let (cw, ch, b2) = (
        size[0].checked_div(cols)?,
        size[1].checked_div(rows)?,
        border.checked_mul(2)?,
    );
    let (w, h) = (cw.checked_sub(b2)?, ch.checked_sub(b2)?);
    let at = |o: u32, n: u32, c: u32| o.checked_add(n.checked_mul(c)?)?.checked_add(border);
    (i / cols < rows).then_some(())?;
    Some(Rect {
        name: 0,
        x: at(origin[0], i % cols, cw)?,
        y: at(origin[1], i / cols, ch)?,
        w,
        h,
        pivot: [(w / 2) as i32, (h / 2) as i32],
    })
}

/// `a × b`, refused where it overflows (or, under the seed, wrapped).
pub(crate) fn product(a: u64, b: u64, seeds: Seeded) -> Result<u64, Refused> {
    match seeds.has(ReadSeed::WrappingSize) {
        true => Ok(a.wrapping_mul(b)),
        false => a.checked_mul(b).ok_or(Refused::Overflow),
    }
}

/// A picture's decoded RGBA bytes, kept within every reader's address space.
pub(crate) fn decoded_size(width: u32, height: u32, seeds: Seeded) -> Result<u64, Refused> {
    if seeds.has(ReadSeed::DecodedSizeUnchecked) || seeds.has(ReadSeed::WrappingSize) {
        return Ok(0);
    }
    let bytes =
        product(width.into(), height.into(), seeds).and_then(|pixels| product(pixels, 4, seeds))?;
    (bytes <= u64::from(u32::MAX))
        .then_some(bytes)
        .ok_or(Refused::Overflow)
}

/// Whether `bytes` holds exactly `size` bytes (or, under the seed, anything).
pub(crate) fn sized(bytes: &[u8], size: u64, seeds: Seeded) -> Result<(), Refused> {
    (bytes.len() as u64 == size || seeds.has(ReadSeed::LengthUnchecked))
        .then_some(())
        .ok_or(Refused::Length)
}

fn header(bytes: &[u8], kind: u8, size: usize, seeds: Seeded) -> Result<(), Refused> {
    if bytes.len() < 6 {
        return Err(Refused::Short);
    }
    if bytes[..4] != MAGIC {
        return Err(Refused::Magic);
    }
    if bytes[4] != kind {
        return Err(Refused::Kind);
    }
    if bytes[5] != VERSION && !seeds.has(ReadSeed::VersionUnchecked) {
        return Err(Refused::Version);
    }
    (bytes.len() >= size).then_some(()).ok_or(Refused::Short)
}

/// Reads a picture record's header and rectangles.
pub fn picture(bytes: &[u8]) -> Result<PictureRecord<'_>, Refused> {
    read_picture(bytes, Seeded::default())
}

/// [`picture`] with a check broken.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn picture_seeded(bytes: &[u8], seed: ReadSeed) -> Result<PictureRecord<'_>, Refused> {
    read_picture(bytes, Seeded(Some(seed)))
}

fn read_picture(bytes: &[u8], seeds: Seeded) -> Result<PictureRecord<'_>, Refused> {
    let record = opened(bytes, seeds)?;
    record.data(seeds)?;
    Ok(record)
}

/// A picture record's header, sizes and the offsets of its parts, checked: no
/// byte of its data is read.
pub(crate) fn opened(bytes: &[u8], seeds: Seeded) -> Result<PictureRecord<'_>, Refused> {
    header(bytes, 1, PICTURE_HEADER, seeds)?;
    let sampling = match bytes[6] {
        0 => Sampling::Nearest,
        1 => Sampling::Linear,
        _ => return Err(Refused::Field),
    };
    if bytes[7] > 1 || bytes[16] > 1 || bytes[18] != 0 || bytes[19] != 0 {
        return Err(Refused::Field);
    }
    let [width, height, a, b] = [8, 12, 20, 24].map(|at| u32_at(bytes, at));
    let border = u32::from(bytes[17]);
    if width == 0 || height == 0 || a == 0 {
        return Err(Refused::Empty);
    }
    decoded_size(width, height, seeds)?;
    let area = product(width.into(), height.into(), seeds)?;
    let rects = match bytes[16] {
        0 => 0,
        _ if b != 0 => return Err(Refused::Field),
        _ => product(a.into(), RECT as u64, seeds)?,
    };
    let at = PICTURE_HEADER as u64 + rects;
    let (entries, pixels) = match bytes[7] {
        0 => (0, product(area, 4, seeds)?),
        _ => {
            if at + 4 > bytes.len() as u64 {
                return Err(Refused::Length);
            }
            let count = u32_at(bytes, at as usize);
            if (count == 0 || count > 256) && !seeds.has(ReadSeed::PaletteUnchecked) {
                return Err(Refused::Palette);
            }
            (4 + product(count.into(), 4, seeds)?, area)
        }
    };
    let size = (at + entries).checked_add(pixels);
    sized(bytes, size.ok_or(Refused::Overflow)?, seeds)?;
    let (at, entries) = (at as usize, entries as usize);
    let cut = match bytes[16] {
        0 => Ok([a, b]),
        _ => Err(&bytes[PICTURE_HEADER..at]),
    };
    let record = PictureRecord {
        width,
        height,
        sampling,
        border,
        cut,
        palette: &bytes[(at + 4).min(at + entries)..at + entries],
        body: &bytes[at + entries..at + entries + pixels as usize],
    };
    Ok(record)
}

impl PictureRecord<'_> {
    /// The one pass over a record's data that opening it leaves: each palette
    /// index against its palette, each named rectangle inside the picture.
    /// Returns the indices and rectangles it visited.
    pub(crate) fn data(&self, seeds: Seeded) -> Result<u64, Refused> {
        let ([width, height], count) = ([self.width, self.height], self.palette.len() / 4);
        let indexed = count > 0 && !seeds.has(ReadSeed::IndexUnchecked);
        if indexed && self.body.iter().any(|i| usize::from(*i) >= count) {
            return Err(Refused::Index);
        }
        let visited = [0, self.body.len() as u64][usize::from(indexed)];
        match self.cut {
            Ok([cols, rows]) => {
                let fits = |n: u32, c: u32| n.is_multiple_of(c) && n / c > 2 * self.border;
                if rows == 0 || !fits(width, cols) || !fits(height, rows) {
                    return Err(Refused::Grid);
                }
                Ok(visited)
            }
            Err(_) if seeds.has(ReadSeed::RectsUnchecked) => Ok(visited),
            Err(_) => {
                for i in 0..self.frames() {
                    let r = self.rect(i).ok_or(Refused::Rect)?;
                    let inside =
                        |at: u32, n: u32, of: u32| u64::from(at) + u64::from(n) <= of.into();
                    if r.w == 0 || r.h == 0 || !inside(r.x, r.w, width) || !inside(r.y, r.h, height)
                    {
                        return Err(Refused::Rect);
                    }
                }
                Ok(visited + u64::from(self.frames()))
            }
        }
    }
}

impl<'a> PictureRecord<'a> {
    /// The rectangles: a grid's cells, or the named ones.
    pub fn frames(&self) -> u32 {
        match self.cut {
            Ok([cols, rows]) => cols.saturating_mul(rows),
            Err(rects) => (rects.len() / RECT) as u32,
        }
    }

    /// The `i`th rectangle, in record pixels.
    pub fn rect(&self, i: u32) -> Option<Rect> {
        let size = [self.width, self.height];
        match self.cut {
            Ok(cells) => cell(size, cells, self.border, [0, 0], i),
            Err(rects) => {
                let at = (i as usize).checked_mul(RECT)?;
                Some(rect_from(rects.get(at..at.checked_add(RECT)?)?))
            }
        }
    }

    /// The rectangle named `name`'s hash, by a scan of the few a picture has.
    pub fn named(&self, name: u64) -> Option<Rect> {
        (0..self.frames())
            .filter_map(|i| self.rect(i))
            .find(|r| r.name == name && self.cut.is_err())
    }

    /// The bytes of the pixels, decoded.
    pub fn pixel_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Row `y`'s pixels into `out`, in either coding: rows as differences add
    /// the row's bytes to the row above (`above`, decoded; none for the top
    /// row), a palette looks each index up and reads no `above`. Refused where
    /// `y` or a length does not fit, and for nothing in the record's data.
    pub fn row_into(&self, y: u32, above: Option<&[u8]>, out: &mut [u8]) -> Result<(), Refused> {
        let n = self.width as usize * 4;
        let above_fits = above.is_none_or(|a| a.len() == n) && (y == 0) == above.is_none();
        if y >= self.height || out.len() != n || !above_fits {
            return Err(Refused::Length);
        }
        self.row(y as usize, above, out)
    }

    fn row(&self, y: usize, above: Option<&[u8]>, out: &mut [u8]) -> Result<(), Refused> {
        let w = self.width as usize;
        if self.palette.is_empty() {
            let coded = &self.body[y * w * 4..][..w * 4];
            match above {
                Some(above) => {
                    let rows = out.iter_mut().zip(coded).zip(above);
                    rows.for_each(|((o, c), a)| *o = c.wrapping_add(*a));
                }
                None => out.copy_from_slice(coded),
            }
            return Ok(());
        }
        for (o, i) in out.chunks_exact_mut(4).zip(&self.body[y * w..][..w]) {
            let at = usize::from(*i) * 4;
            o.copy_from_slice(&self.palette[at..at + 4]);
        }
        Ok(())
    }

    /// Every pixel into `out`, which holds [`pixel_bytes`](Self::pixel_bytes).
    pub fn pixels_into(&self, out: &mut [u8]) -> Result<(), Refused> {
        let n = self.width as usize * 4;
        if out.len() != self.pixel_bytes() {
            return Err(Refused::Length);
        }
        if !self.palette.is_empty() {
            let mut rows = out.chunks_exact_mut(n).enumerate();
            return rows.try_for_each(|(y, row)| self.row(y, None, row));
        }
        out.copy_from_slice(self.body);
        for y in 1..self.height as usize {
            let (above, row) = out[(y - 1) * n..(y + 1) * n].split_at_mut(n);
            row.iter_mut()
                .zip(above)
                .for_each(|(o, a)| *o = o.wrapping_add(*a));
        }
        Ok(())
    }
}

/// Reads a sound record's header. Register raw and packed cues the same way.
///
/// ```
/// use exact_game_asset::record;
/// use exact_game_audio::{Audio, Samples, Source};
///
/// # let bytes = record::write_packed_sound(48_000, 1, &[0, 4, -7, 0]);
/// let cue = record::sound(&bytes)?;
/// let mut pcm = vec![0; cue.len()];
/// cue.samples_into(&mut pcm)?;
/// let samples = match cue.channels {
///     1 => Samples::mono(cue.rate, pcm),
///     _ => Samples::stereo(cue.rate, pcm),
/// };
/// let bank = Audio::new().sound("sfx/bell.wav", Source::Samples(samples));
/// # Ok::<(), exact_game_asset::Refused>(())
/// ```
pub fn sound(bytes: &[u8]) -> Result<SoundRecord<'_>, Refused> {
    read_sound(bytes, Seeded::default())
}

/// [`sound`] with a check broken.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn sound_seeded(bytes: &[u8], seed: ReadSeed) -> Result<SoundRecord<'_>, Refused> {
    read_sound(bytes, Seeded(Some(seed)))
}

fn read_sound(bytes: &[u8], seeds: Seeded) -> Result<SoundRecord<'_>, Refused> {
    header(bytes, 2, SOUND_HEADER, seeds)?;
    let channels = u32::from(bytes[6]);
    if !(1..=2).contains(&channels) || bytes[7] > 1 {
        return Err(Refused::Field);
    }
    let (rate, count) = (u32_at(bytes, 8), u32_at(bytes, 12));
    if rate == 0 || count == 0 {
        return Err(Refused::Empty);
    }
    if !count.is_multiple_of(channels) && !seeds.has(ReadSeed::ChannelsUnchecked) {
        return Err(Refused::Samples);
    }
    sized(bytes, SOUND_HEADER as u64 + 2 * u64::from(count), seeds)?;
    Ok(SoundRecord {
        rate,
        channels,
        packed: bytes[7] == 1,
        samples: &bytes[SOUND_HEADER..],
    })
}

impl SoundRecord<'_> {
    /// The samples, every channel's.
    pub fn len(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Frames: the samples of one channel.
    pub fn frames(&self) -> u32 {
        (self.len() / self.channels as usize) as u32
    }

    /// Decodes either coding into exactly [`len`](Self::len) samples without
    /// allocating. Do this once when registering the sound with the bank.
    pub fn samples_into(&self, out: &mut [i16]) -> Result<(), Refused> {
        if out.len() != self.len() {
            return Err(Refused::Length);
        }
        if !self.packed {
            for (o, &s) in out.iter_mut().zip(self.samples.as_chunks::<2>().0) {
                *o = i16::from_le_bytes(s);
            }
            return Ok(());
        }
        let (lo, hi) = self.samples.split_at(out.len());
        let channels = 1 + usize::from(self.channels == 2);
        for mut i in 0..channels {
            let (mut second, mut first, mut value) = (0i16, 0i16, 0i16);
            while i < out.len() {
                let code = u16::from_le_bytes([lo[i], hi[i]]);
                let delta = (code >> 1) as i16 ^ -((code & 1) as i16);
                second = second.wrapping_add(delta);
                first = first.wrapping_add(second);
                value = value.wrapping_add(first);
                out[i] = value;
                i += channels;
            }
        }
        Ok(())
    }
}

/// The colours of `pixels`, in order of first use; none where there are more
/// than 256.
pub fn palette(pixels: &[u8]) -> Option<Vec<[u8; 4]>> {
    let (mut sorted, mut used, mut last) = (Vec::new(), Vec::new(), None);
    for p in pixels.chunks_exact(4) {
        let c = [p[0], p[1], p[2], p[3]];
        if last == Some(c) {
            continue;
        }
        last = Some(c);
        if let Err(at) = sorted.binary_search(&c) {
            if sorted.len() == 256 {
                return None;
            }
            sorted.insert(at, c);
            used.push(c);
        }
    }
    Some(used)
}

/// A picture record: `pixels` are `width × height` straight-alpha `Rgba8Unorm`
/// pixels, already laid out with their borders. A picture of at most 256
/// colours is written as a palette, any other as rows of differences.
///
/// # Panics
/// Where the record would not read back: the bake checks first.
pub fn write_picture(
    size: [u32; 2],
    sampling: Sampling,
    border: u8,
    cut: Cut,
    pixels: &[u8],
) -> Vec<u8> {
    let [width, height] = size;
    let palette = palette(pixels);
    let mut out = MAGIC.to_vec();
    out.extend([1, VERSION, sampling as u8, u8::from(palette.is_some())]);
    out.extend(width.to_le_bytes());
    out.extend(height.to_le_bytes());
    let (form, a, b) = match cut {
        Cut::Grid { cols, rows } => (0, cols, rows),
        Cut::Rects(rects) => (1, rects.len() as u32, 0),
    };
    out.extend([form, border, 0, 0]);
    out.extend(a.to_le_bytes());
    out.extend(b.to_le_bytes());
    if let Cut::Rects(rects) = cut {
        rects.iter().for_each(|r| put_rect(&mut out, r));
    }
    if let Some(entries) = palette {
        out.extend((entries.len() as u32).to_le_bytes());
        entries.iter().for_each(|e| out.extend(e));
        let mut sorted: Vec<([u8; 4], u8)> = entries.into_iter().zip(0..=255).collect();
        sorted.sort_unstable();
        let index = |p: &[u8]| sorted[sorted.partition_point(|s| s.0[..] < *p)].1;
        out.extend(pixels.chunks_exact(4).map(index));
    } else {
        let n = width as usize * 4;
        out.extend(pixels.get(..n).unwrap_or(pixels));
        for (above, row) in pixels.chunks_exact(n).zip(pixels.chunks_exact(n).skip(1)) {
            out.extend(row.iter().zip(above).map(|(r, a)| r.wrapping_sub(*a)));
        }
    }
    assert!(picture(&out).is_ok(), "a picture record the reader refuses");
    out
}

/// A sound record of interleaved samples.
///
/// # Panics
/// Where the record would not read back.
pub fn write_sound(rate: u32, channels: u8, samples: &[i16]) -> Vec<u8> {
    write_pcm(rate, channels, samples, false)
}

/// A lossless alternative to [`write_sound`] for PCM delivered under Brotli.
/// Measure both for each cue. Packing can increase the transfer cost of noise.
///
/// Take each channel's third differences modulo 2¹⁶ from zero history, then
/// zigzag the signed results. All low bytes precede all high bytes, each in
/// interleaved order. Both codings store two bytes per sample.
///
/// # Panics
/// Where the record would not read back.
pub fn write_packed_sound(rate: u32, channels: u8, samples: &[i16]) -> Vec<u8> {
    write_pcm(rate, channels, samples, true)
}

fn write_pcm(rate: u32, channels: u8, samples: &[i16], packed: bool) -> Vec<u8> {
    let size = SOUND_HEADER + size_of_val(samples);
    let mut out = Vec::with_capacity(size);
    out.extend(MAGIC);
    out.extend([2, VERSION, channels, u8::from(packed)]);
    out.extend(rate.to_le_bytes());
    out.extend((samples.len() as u32).to_le_bytes());
    if packed {
        out.resize(size, 0);
        let (lo, hi) = out[SOUND_HEADER..].split_at_mut(samples.len());
        let mut history = [[0i16; 3]; 2];
        let channel_mask = usize::from(channels == 2);
        for (i, &sample) in samples.iter().enumerate() {
            let mut delta = sample;
            for previous in &mut history[i & channel_mask] {
                delta = delta.wrapping_sub(std::mem::replace(previous, delta));
            }
            let code = ((delta as u16) << 1) ^ ((delta >> 15) as u16);
            [lo[i], hi[i]] = code.to_le_bytes();
        }
    } else {
        samples.iter().for_each(|s| out.extend(s.to_le_bytes()));
    }
    assert!(sound(&out).is_ok(), "a sound record the reader refuses");
    out
}
