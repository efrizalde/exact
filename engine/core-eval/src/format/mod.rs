//! The linked capability `format`: `formatDate`, `formatDay`, `formatNumber`,
//! `toFixed` and `formatDecimal` (LLP 1102 §3.2, decided (c)).
//!
//! @ref LLP 1054.000.003 D2 (dates), D3 (compact numbers), D7 (bounded
//! input), D8 (linked by use, the router's way); LLP 1116 D8 (decimal,
//! currency and percent numbers); LLP 1116.020 D8 (a day's label)
//!
//! [`formatting`] selects the locale from the plan's baked tables.
//! Generated call steps use individual `en-US` helpers directly. Keeping those
//! helpers inside the evaluator avoids exporting them alongside the steps
//! in release products (LLP 1190 C7).

#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
mod locale;

use core::fmt::Write;
use exact_num::date::{civil, MONTHS, WEEKDAYS};
use exact_num::push_js as push_number;
use exact_plan::{Plan, Stdlib, Value};
use exact_stdlib::time::{iso_day, wall_ms};

/// A `format` entry's value; `None` when `f` is not one, or its arguments
/// don't fit it (a style the compiler would have refused). A localized
/// entry's last argument is the format locale: `""` (or none) is `en-US`,
/// else a table of `plan` whose format data it reads.
pub fn formatting(f: Stdlib, args: &[Value], plan: &Plan) -> Option<Value> {
    if f.localized() {
        let locale = match args.get(f.arity() - 1) {
            Some(v) => v.as_str()?,
            None => "",
        };
        if !locale.is_empty() {
            let (data, cycle) = plan.format_data(locale)?;
            return locale::formatting(f, args, data, cycle);
        }
    }
    match f {
        Stdlib::FormatDate => format_date(args),
        Stdlib::FormatDay => format_day(args),
        Stdlib::FormatNumber => format_number(args),
        Stdlib::ToFixed => fixed(args),
        Stdlib::FormatDecimal => decimal(args),
        _ => None,
    }
}

fn num(args: &[Value], i: usize) -> Option<f64> {
    args.get(i).and_then(Value::as_number)
}

fn style(args: &[Value], i: usize) -> Option<&str> {
    args.get(i).and_then(Value::as_str)
}

/// `formatDate(input, utcOffset, style)` in `en-US`. Each `en-US` entry is its own
/// function, so a product that calls one links that one.
pub(super) fn format_date(args: &[Value]) -> Option<Value> {
    let style = match style(args, 2)? {
        "medium" => Style::Medium,
        "month-year" => Style::MonthYear,
        "month-day" => Style::MonthDay,
        "iso" => Style::Iso,
        _ => return None,
    };
    Some(match date_wall(args.first()?, num(args, 1)?) {
        Some(wall) => Value::str(&date(wall, style)),
        None => Value::str(""),
    })
}

/// `formatDay(then, now, utcOffset, mode)` in `en-US`.
pub(super) fn format_day(args: &[Value]) -> Option<Value> {
    let mode = match style(args, 3)? {
        "day" => DayMode::Day,
        "day-time" => DayMode::DayTime,
        "list" => DayMode::List,
        "section" => DayMode::Section,
        _ => return None,
    };
    Some(day_label(num(args, 0)?, num(args, 1)?, num(args, 2)?, mode))
}

/// `formatNumber(n, style, code or digits)` in `en-US`.
pub(super) fn format_number(args: &[Value]) -> Option<Value> {
    Some(match (style(args, 1)?, num(args, 2)) {
        ("compact", _) => compact(num(args, 0)?),
        ("decimal", Some(d)) => decimal_digits(num(args, 0)?, digits(d, 100)? as usize),
        (other, _) => styled(num(args, 0)?, other, style(args, 2).unwrap_or(""))?,
    })
}

/// `toFixed(x, digits)`.
pub(super) fn fixed(args: &[Value]) -> Option<Value> {
    Some(to_fixed(num(args, 0)?, digits(num(args, 1)?, 100)?))
}

/// `formatDecimal(units, digits)`.
pub(super) fn decimal(args: &[Value]) -> Option<Value> {
    Some(format_decimal(num(args, 0)?, digits(num(args, 1)?, 20)?))
}

/// A timestamp's shifted wall time, or a day key's midnight without a zone
/// shift. Both keep the formatters' offset and year bounds.
fn date_wall(input: &Value, offset: f64) -> Option<f64> {
    if let Some(epoch) = input.as_number() {
        return wall_ms(epoch, offset);
    }
    wall_ms(0.0, offset)?;
    let days = iso_day(input.as_str()?)?;
    Some(days as f64 * 86_400_000.0)
}

/// A `formatDate` style.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Medium,
    MonthYear,
    MonthDay,
    Iso,
}

/// `Sep 26, 2026` (`{ dateStyle: "medium" }`), `September 2026`
/// (`{ month: "long", year: "numeric" }`), `Sep 26` (`{ month: "short", day:
/// "numeric" }`) or `2026-09-26` (LLP 1102 §3.4: the
/// date part of `toISOString`) of a wall time in range. `en-US`'s short months are the first three letters of
/// the long ones.
fn date(wall: f64, style: Style) -> String {
    let (year, month, day) = civil(day_index(wall));
    let mut out = String::with_capacity(16);
    if style == Style::Iso {
        // `wall_ms` admits years 1–9999 only (D7), so four digits always.
        write!(out, "{year:04}-{month:02}-{day:02}").unwrap();
        return out;
    }
    let name = MONTHS[month as usize - 1];
    if style == Style::MonthDay {
        out.push_str(&name[..3]);
        out.push(' ');
        push_number(f64::from(day), &mut out);
        return out;
    }
    if style == Style::MonthYear {
        out.push_str(name);
    } else {
        out.push_str(&name[..3]);
        out.push(' ');
        push_number(f64::from(day), &mut out);
        out.push(',');
    }
    out.push(' ');
    push_number(year as f64, &mut out);
    out
}

/// A `formatDay` mode.
#[derive(Clone, Copy, PartialEq)]
enum DayMode {
    Day,
    DayTime,
    List,
    Section,
}

/// `formatDay(thenMs, nowMs, utcOffset, mode)` (LLP 1116.020 D8): `then`'s
/// day counted from `now`'s in the offset's calendar days, as Foundation's
/// relative date formatting (`doesRelativeDateFormatting`) and Mail's list
/// name them in `en-US`:
///
/// - `Day`: `Today`, `Yesterday`, `Tomorrow`, else the medium date;
/// - `DayTime`: that, ` at `, and the short time (`Oct 11, 2026 at 4:42 PM`);
/// - `List`: the short time today, `Yesterday`, the weekday two to six days
///   back (seven back is today's weekday, so a date), else `M/D/YY`, as
///   `{ dateStyle: "short" }` prints it, a later day's too;
/// - `Section`: a chat's day separator: `Today`,
///   `Yesterday`, `Tomorrow`, the weekday two to six days either side, else
///   the weekday, month and day (`Thu, Oct 15`), with the year when it is
///   not `now`'s (`Sun, May 4, 2025`).
///
/// `""` when either instant is invalid (D7).
fn day_label(then: f64, now: f64, offset: f64, mode: DayMode) -> Value {
    let (Some(wall), Some(today)) = (wall_ms(then, offset), wall_ms(now, offset)) else {
        return Value::str("");
    };
    let (days, today_days) = (day_index(wall), day_index(today));
    let apart = days - today_days;
    let time = || Value::str(&exact_stdlib::time::format_time(then, offset, false));
    if mode == DayMode::Section {
        return Value::str(&match apart {
            0 => "Today".to_owned(),
            -1 => "Yesterday".to_owned(),
            1 => "Tomorrow".to_owned(),
            -6..=6 => WEEKDAYS[(days + 4).rem_euclid(7) as usize].to_owned(),
            _ => {
                let (year, month, day) = civil(days);
                let mut out = format!(
                    "{}, {} ",
                    &WEEKDAYS[(days + 4).rem_euclid(7) as usize][..3],
                    &MONTHS[month as usize - 1][..3]
                );
                push_number(f64::from(day), &mut out);
                if year != civil(today_days).0 {
                    out.push_str(", ");
                    push_number(year as f64, &mut out);
                }
                out
            }
        });
    }
    if mode == DayMode::List {
        return match apart {
            0 => time(),
            -1 => Value::str("Yesterday"),
            -6..=-2 => Value::str(WEEKDAYS[(days + 4).rem_euclid(7) as usize]),
            _ => {
                let (year, month, day) = civil(days);
                let mut out = String::with_capacity(8);
                push_number(f64::from(month), &mut out);
                out.push('/');
                push_number(f64::from(day), &mut out);
                out.push('/');
                let yy = year.rem_euclid(100) as u8;
                out.push(char::from(b'0' + yy / 10));
                out.push(char::from(b'0' + yy % 10));
                Value::str(&out)
            }
        };
    }
    let mut out = match apart {
        0 => "Today".to_owned(),
        -1 => "Yesterday".to_owned(),
        1 => "Tomorrow".to_owned(),
        _ => date(wall, Style::Medium),
    };
    if mode == DayMode::DayTime {
        out.push_str(" at ");
        out.push_str(time().as_str().unwrap_or_default());
    }
    Value::str(&out)
}

fn day_index(wall: f64) -> i64 {
    #[cfg(not(exact_core_no_std))]
    let floor = f64::floor;
    #[cfg(exact_core_no_std)]
    let floor = libm::floor;
    floor(wall / 86_400_000.) as i64
}

/// One carry digit, 309 integer digits for the largest finite f64, two
/// places for percent and up to 100 fraction digits. This also covers
/// the smallest subnormal, whose shortest decimal ends at place 324.
struct Decimal {
    bytes: [u8; 412],
    end: usize,
    point: Option<usize>,
}

impl Write for Decimal {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for byte in s.bytes() {
            if byte == b'.' {
                self.point = Some(self.end);
            } else {
                self.bytes[self.end] = byte;
                self.end += 1;
            }
        }
        Ok(())
    }
}

impl Decimal {
    const EMPTY: Self = Self {
        bytes: [b'0'; 412],
        end: 1,
        point: None,
    };

    /// Compact notation truncates the shortest decimal. A value below one
    /// has no integer digits when choosing the magnitude and precision.
    fn shortest(&mut self, n: f64) -> (usize, &[u8]) {
        write!(self, "{}", exact_num::Shortest(n.abs())).unwrap();
        let start = if self.bytes[1] == b'0' { 2 } else { 1 };
        (
            self.point.unwrap_or(self.end) - start,
            &self.bytes[start..self.end],
        )
    }

    /// Keep the even shortest spelling on a tie, then round half away
    /// from zero at the requested precision. Slot zero absorbs any carry.
    fn rounded(&mut self, n: f64, shift: usize, min: usize, max: usize) -> (&[u8], &[u8]) {
        let x = n.abs();
        let mut exponent = 0i32;
        if (1e-6..1e21).contains(&x) || x == 0. {
            write!(self, "{}", exact_num::Shortest(x)).unwrap();
        }
        // As in exact_num::push_js, fewer than 16 digits cannot tie.
        if self.end == 1 || self.end - 1 >= 16 {
            *self = Self::EMPTY;
            let text = exact_num::js(x);
            if let Some((mantissa, exp)) = text.split_once('e') {
                exponent = exp.parse().unwrap();
                // Leave the leading fractional zeros in place for negative exponents.
                self.end += (-exponent).max(0) as usize;
                self.write_str(mantissa).unwrap();
            } else {
                self.write_str(&text).unwrap();
            }
        }
        let point = self.point.unwrap_or(self.end) as i32 + exponent;
        let point = usize::try_from(point).unwrap() + shift;
        let cut = point + max;
        let digits = &mut self.bytes;
        if digits[cut] >= b'5' {
            let i = digits[..cut].iter().rposition(|&d| d != b'9').unwrap();
            digits[i] += 1;
            digits[i + 1..cut].fill(b'0');
        }
        let first = digits[..point]
            .iter()
            .position(|&d| d != b'0')
            .unwrap_or(point - 1);
        let frac = &digits[point..cut];
        (&digits[first..point], trim_fraction(frac, min))
    }
}

fn trim_fraction(frac: &[u8], min: usize) -> &[u8] {
    let kept = frac.iter().rposition(|&d| d != b'0').map_or(0, |i| i + 1);
    &frac[..kept.max(min)]
}

fn compact_parts(digits: &[u8], cut: usize) -> (&[u8], &[u8]) {
    let (int, frac) = digits.split_at(cut);
    let places = match int.len() {
        0 => frac.iter().position(|&d| d != b'0').unwrap_or(frac.len()) + 2,
        1 => 1,
        _ => 0,
    };
    let kept = trim_fraction(&frac[..places.min(frac.len())], 0);
    (if int.is_empty() { b"0" } else { int }, kept)
}

/// `Intl.NumberFormat("en-US", { notation: "compact", roundingMode: "trunc",
/// signDisplay: "negative" })`, from the value's shortest decimal digits as
/// ICU reads them: `1.2K`, `999K`, `0.29`, `-1.2K`, `0` for `-0`, `10,000T`.
///
/// - The suffix is chosen from the unrounded magnitude: K from 10³, M from
///   10⁶, B from 10⁹, T from 10¹² and for everything above.
/// - Compact's default precision keeps every integer digit and, below 10,
///   two significant digits; truncation never carries, so the suffix stands.
/// - Grouping is `min2`: only an integer part of five digits or more.
/// - A non-finite value is `""` (Intl prints `NaN` and `∞`; D7).
fn compact(n: f64) -> Value {
    if !n.is_finite() {
        return Value::str("");
    }
    if n == 0.0 {
        return Value::str("0");
    }
    let mut decimal = Decimal::EMPTY;
    let (len, digits) = decimal.shortest(n);
    let scale = (len.saturating_sub(1) / 3).min(4);
    let (int, kept) = compact_parts(digits, len - 3 * scale);
    let mut out = String::with_capacity(int.len() + kept.len() + 8);
    if n < 0.0 {
        out.push('-');
    }
    for (i, &digit) in int.iter().enumerate() {
        if int.len() >= 5 && i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(digit));
    }
    if !kept.is_empty() {
        out.push('.');
        out.push_str(core::str::from_utf8(kept).unwrap());
    }
    if scale > 0 {
        out.push(['K', 'M', 'B', 'T'][scale - 1]);
    }
    Value::str(&out)
}

/// The ISO 4217 codes `formatNumber(n, "currency", code)` takes (LLP 1116
/// D8), each with its `en-US` symbol and fraction digits, as Bun 1.4.2's
/// `Intl.NumberFormat("en-US", { style: "currency", currency })` (ICU 78.1)
/// prints them. A symbol that ends in a letter is set apart from the number
/// by a no-break space (`CHF 5.00`), as ICU's currency spacing does.
const CURRENCIES: [(&str, &str, u32); 24] = [
    ("USD", "$", 2),
    ("EUR", "€", 2),
    ("GBP", "£", 2),
    ("JPY", "¥", 0),
    ("CNY", "CN¥", 2),
    ("INR", "₹", 2),
    ("CAD", "CA$", 2),
    ("AUD", "A$", 2),
    ("NZD", "NZ$", 2),
    ("HKD", "HK$", 2),
    ("SGD", "SGD", 2),
    ("CHF", "CHF", 2),
    ("SEK", "SEK", 2),
    ("NOK", "NOK", 2),
    ("DKK", "DKK", 2),
    ("PLN", "PLN", 2),
    ("MXN", "MX$", 2),
    ("BRL", "R$", 2),
    ("KRW", "₩", 0),
    ("ZAR", "ZAR", 2),
    ("TWD", "NT$", 2),
    ("ILS", "₪", 2),
    ("PHP", "₱", 2),
    ("VND", "₫", 0),
];

/// `formatNumber(n, "decimal" | "currency" | "percent")` (LLP 1116 D8):
/// `Intl.NumberFormat("en-US")` with `{}`, `{ style: "currency", currency }`
/// or `{ style: "percent" }`, from the value's shortest decimal digits as
/// ICU reads them ([`Decimal::rounded`]: `1.005` is `$1.01`, where `toFixed` says
/// `1.00`):
///
/// - `decimal` keeps at most three fraction digits, `currency` exactly the
///   code's, `percent` none after moving the point two places right;
/// - the cut rounds half away from zero (`halfExpand`), and may carry into
///   a new integer digit (`999.9995` is `1,000`);
/// - the integer part is grouped by threes from four digits;
/// - a negative value, `-0` and one that rounds to zero included, is signed
///   before the symbol: `-0`, `-$5.00`, `-0%`;
/// - a non-finite value is `""`, as every format's is (D7).
///
/// `None` for a style or code the compiler would have refused.
fn styled(n: f64, style: &str, code: &str) -> Option<Value> {
    styled_in(n, style, code, None)
}

/// `formatNumber(n, "decimal", digits)`: [`styled`]'s `decimal` with exactly
/// `digits` fraction digits (`minimumFractionDigits` and
/// `maximumFractionDigits` both `digits`).
fn decimal_digits(n: f64, digits: usize) -> Value {
    styled_in(n, "decimal", "", Some(digits)).expect("decimal is a style")
}

fn styled_in(n: f64, style: &str, code: &str, digits: Option<usize>) -> Option<Value> {
    let (symbol, min, max, shift) = match style {
        "decimal" => match digits {
            Some(d) => ("", d, d, 0),
            None => ("", 0, 3, 0),
        },
        "percent" => ("", 0, 0, 2),
        "currency" => {
            let &(_, symbol, digits) = CURRENCIES.iter().find(|c| c.0 == code)?;
            (symbol, digits as usize, digits as usize, 0)
        }
        _ => return None,
    };
    if !n.is_finite() {
        return Some(Value::str(""));
    }
    let mut decimal = Decimal::EMPTY;
    let (int, frac) = decimal.rounded(n, shift, min, max);
    let mut out = String::with_capacity(int.len() * 4 / 3 + frac.len() + 8);
    if n.is_sign_negative() {
        out.push('-');
    }
    out.push_str(symbol);
    if symbol.ends_with(|c: char| c.is_ascii_alphabetic()) {
        out.push('\u{a0}');
    }
    for (i, &d) in int.iter().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(char::from(d));
    }
    if !frac.is_empty() {
        out.push('.');
        out.extend(frac.iter().map(|&d| char::from(d)));
    }
    if style == "percent" {
        out.push('%');
    }
    Some(Value::str(&out))
}

/// A digits argument the compiler admitted (a whole-number literal up to
/// `max`); `None` for any other, as for a style it would have refused.
fn digits(d: f64, max: u32) -> Option<u32> {
    ((0.0..=f64::from(max)).contains(&d) && f64::from(d as u32) == d).then_some(d as u32)
}

/// JavaScript's `Number.prototype.toFixed(digits)` (ECMA-262 §21.1.3.3), on
/// the exact binary value: the integer `n` nearest `|x| × 10^digits`, the
/// larger of two (a tie away from zero), so `1.005` at 2 is `1.00`; the
/// sign of any `x < 0` (`-0.001` is `-0.00`, `-0` is `0.00`); `|x| ≥ 10^21`
/// as `toString` prints it. A non-finite `x` is `""` (D7), where JavaScript
/// prints `NaN` or `Infinity`.
fn to_fixed(x: f64, digits: u32) -> Value {
    if !x.is_finite() {
        return Value::str("");
    }
    let mut out = String::new();
    if x.abs() >= 1e21 {
        push_number(x, &mut out);
        return Value::str(&out);
    }
    // |x| = m × 2^e exactly.
    let bits = x.to_bits();
    let (exp, frac) = ((bits >> 52) & 0x7ff, bits & ((1 << 52) - 1));
    let (m, e) = if exp == 0 {
        (frac, -1074)
    } else {
        (frac | 1 << 52, exp as i32 - 1075)
    };
    let mut n = Big::from(m);
    for _ in 0..digits {
        n.mul_add(10, 0);
    }
    if e >= 0 {
        n.shl(e as u32);
    } else {
        // Half an ulp of the result's last place, then the floor: ties up.
        let mut half = Big::from(1);
        half.shl(e.unsigned_abs() - 1);
        n.add(&half);
        n.shr(e.unsigned_abs());
    }
    if x < 0.0 {
        out.push('-');
    }
    push_places(&n.decimal(), digits, &mut out);
    Value::str(&out)
}

/// `formatDecimal(units, digits)` (LLP 1102 §3.2): the integer `units` of a
/// smallest unit as a decimal with `digits` places, exactly; `-0` is `0`;
/// `""` for a count that is not an integer or not finite.
fn format_decimal(units: f64, digits: u32) -> Value {
    #[cfg(not(exact_core_no_std))]
    let not_whole = !units.is_finite() || units.fract() != 0.0;
    #[cfg(exact_core_no_std)]
    let not_whole = !units.is_finite() || libm::trunc(units) != units;
    if not_whole {
        return Value::str("");
    }
    let bits = units.to_bits();
    let (exp, frac) = ((bits >> 52) & 0x7ff, bits & ((1 << 52) - 1));
    let mut n = Big::from(if exp == 0 { frac } else { frac | 1 << 52 });
    let e = exp as i32 - 1075;
    // An integer's bits below its unit are zero, so the shift is exact.
    if e >= 0 {
        n.shl(e as u32);
    } else if exp != 0 {
        n.shr(e.unsigned_abs());
    }
    let mut out = String::new();
    if units < 0.0 {
        out.push('-');
    }
    push_places(&n.decimal(), digits, &mut out);
    Value::str(&out)
}

/// The digits of an integer `n` read as `n / 10^places`: at least one digit
/// before the point, `places` after it, no point for none.
fn push_places(digits: &str, places: u32, out: &mut String) {
    let places = places as usize;
    let pad = (places + 1).saturating_sub(digits.len());
    let padded: String = core::iter::repeat_n('0', pad)
        .chain(digits.chars())
        .collect();
    let (int, frac) = padded.split_at(padded.len() - places);
    out.push_str(int);
    if places > 0 {
        out.push('.');
        out.push_str(frac);
    }
}

/// A natural number in base 2^32, least significant limb first: enough for
/// `toFixed`'s `m × 10^100 / 2^1074` and `formatDecimal`'s `m × 2^971`.
struct Big(Vec<u32>);

impl Big {
    fn from(n: u64) -> Big {
        Big(vec![n as u32, (n >> 32) as u32])
    }

    fn mul_add(&mut self, k: u32, add: u32) {
        let mut carry = u64::from(add);
        for limb in &mut self.0 {
            let t = u64::from(*limb) * u64::from(k) + carry;
            *limb = t as u32;
            carry = t >> 32;
        }
        if carry > 0 {
            self.0.push(carry as u32);
        }
    }

    fn add(&mut self, other: &Big) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        let mut carry = 0u64;
        for (i, limb) in self.0.iter_mut().enumerate() {
            let t = u64::from(*limb) + u64::from(other.0.get(i).copied().unwrap_or(0)) + carry;
            *limb = t as u32;
            carry = t >> 32;
        }
        if carry > 0 {
            self.0.push(carry as u32);
        }
    }

    fn shl(&mut self, bits: u32) {
        let (words, bits) = ((bits / 32) as usize, bits % 32);
        let mut out = vec![0u32; words];
        let mut carry = 0u32;
        for &limb in &self.0 {
            out.push(if bits == 0 {
                limb
            } else {
                limb << bits | carry
            });
            carry = if bits == 0 { 0 } else { limb >> (32 - bits) };
        }
        out.push(carry);
        self.0 = out;
    }

    /// The floor of `self / 2^bits`.
    fn shr(&mut self, bits: u32) {
        let (words, bits) = ((bits / 32) as usize, bits % 32);
        let src = self.0.get(words..).unwrap_or(&[]);
        self.0 = (0..src.len())
            .map(|i| {
                let hi = src.get(i + 1).copied().unwrap_or(0);
                if bits == 0 {
                    src[i]
                } else {
                    src[i] >> bits | hi << (32 - bits)
                }
            })
            .collect();
    }

    /// Decimal digits, no leading zeros (`"0"` for zero).
    fn decimal(mut self) -> String {
        let mut chunks = Vec::new();
        while self.0.iter().any(|&l| l != 0) {
            let mut rem = 0u64;
            for limb in self.0.iter_mut().rev() {
                let t = rem << 32 | u64::from(*limb);
                *limb = (t / 1_000_000_000) as u32;
                rem = t % 1_000_000_000;
            }
            chunks.push(rem as u32);
        }
        let mut out = String::new();
        for (i, chunk) in chunks.iter().rev().enumerate() {
            let mut text = String::new();
            push_number(f64::from(*chunk), &mut text);
            if i > 0 {
                out.extend(core::iter::repeat_n('0', 9 - text.len()));
            }
            out.push_str(&text);
        }
        if out.is_empty() {
            out.push('0');
        }
        out
    }
}
