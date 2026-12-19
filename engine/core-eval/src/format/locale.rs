//! The formatters in a locale other than `en-US`, from the format data the
//! compiler bakes for each strings table (LLP 1054.000.003 D6). The record's fields and template syntax are documented in
//! `contract/lower/src/formats.rs`; the JS target's `format-locale.js` reads the
//! same record the same way. Each entry's rules are the `en-US` ones of
//! [`super`], with the locale's symbols, digits, grouping, templates and
//! names.

use super::{compact_parts, day_index, Decimal, CURRENCIES};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::fmt::Write as _;
use exact_num::date::civil;
use exact_plan::{Stdlib, Value};
use exact_stdlib::time::wall_ms;

/// The record's fields, in `contract_lower::formats::FIELDS`' order.
#[derive(Clone, Copy)]
enum Field {
    Digits,
    Decimal,
    Group,
    Grouping,
    DecimalStyle,
    Percent,
    CurrencyTemplates,
    Currencies,
    Compact,
    Plurals,
    Medium,
    MediumNames,
    MonthYear,
    MonthYearNames,
    Short,
    ShortNames,
    Weekdays,
    Time,
    TimePeriods,
    Time12,
    Time12Periods,
    Time23,
    Time23Periods,
    DateTime,
    Days,
    WeekdayDate,
    WeekdayDateNames,
    WeekdayYear,
    WeekdayYearNames,
    WeekdayLabels,
    MonthDay,
    MonthDayNames,
    Time2Digit,
    Time2DigitPeriods,
    Time2Digit12,
    Time2Digit12Periods,
    Time2Digit23,
    Time2Digit23Periods,
}

const FIELD_COUNT: usize = Field::Time2Digit23Periods as usize + 1;
type Digits<'a> = [&'a str; 10];
type Symbols<'a> = (&'a str, &'a str, &'a str);

fn push_digits(table: &Digits<'_>, slice: &[u8], out: &mut String) {
    if table[0].is_empty() {
        out.push_str(core::str::from_utf8(slice).expect("ascii"));
    } else {
        for &d in slice {
            out.push_str(table[usize::from(d - b'0')]);
        }
    }
}

fn push_u32(table: &Digits<'_>, mut v: u32, width: usize, out: &mut String) {
    let mut buf = [b'0'; 10];
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    push_digits(table, &buf[pos.min(buf.len() - width)..], out);
}

struct Record<'a> {
    rest: core::str::Split<'a, char>,
    parsed: usize,
    fields: [&'a str; FIELD_COUNT],
}

impl<'a> Record<'a> {
    fn get(&mut self, f: Field) -> &'a str {
        let target = f as usize;
        while self.parsed <= target {
            self.fields[self.parsed] = self.rest.next().unwrap_or("");
            self.parsed += 1;
        }
        self.fields[target]
    }

    fn item(&mut self, f: Field, i: usize) -> &'a str {
        self.get(f).split('\u{1f}').nth(i).unwrap_or("")
    }

    fn symbols(&mut self) -> Symbols<'a> {
        (
            self.get(Field::Decimal),
            self.get(Field::Group),
            self.get(Field::Grouping),
        )
    }

    fn digits(&mut self) -> Digits<'a> {
        let (mut table, digits) = ([""; 10], self.get(Field::Digits));
        if !digits.is_empty() {
            for (slot, (i, ch)) in table.iter_mut().zip(digits.char_indices()) {
                *slot = &digits[i..i + ch.len_utf8()];
            }
        }
        table
    }

    /// Group from the right with the primary size once, then the secondary
    /// size. Compact notation needs at least two digits beyond the first group.
    fn write_body_in(
        digits: &Digits<'_>,
        int: &[u8],
        frac: &[u8],
        least: usize,
        (decimal, group, grouping): Symbols<'_>,
        out: &mut String,
    ) {
        let g = grouping.as_bytes();
        let size = |i: usize| g.get(i).map_or(3, |b| usize::from(b - b'0'));
        let (primary, secondary) = (size(0), size(1));
        let grouped = int.len() >= primary + least.max(size(2));
        for (i, &d) in int.iter().enumerate() {
            let left = int.len() - i;
            if i > 0 && grouped && left >= primary && (left - primary).is_multiple_of(secondary) {
                out.push_str(group);
            }
            push_digits(digits, &[d], out);
        }
        if !frac.is_empty() {
            out.push_str(decimal);
            push_digits(digits, frac, out);
        }
    }

    fn signed(pair: &'a str, negative: bool) -> &'a str {
        pair.split(['\u{1f}', '\u{1d}'])
            .nth(usize::from(negative))
            .unwrap_or("{#}")
    }
}

fn write_pair(
    mut tpl: &str,
    a: &str,
    b: &str,
    out: &mut String,
    mut f: impl FnMut(bool, &mut String),
) {
    while let Some(pos) = tpl.find('{') {
        out.push_str(&tpl[..pos]);
        let rest = &tpl[pos..];
        if let Some(after) = rest.strip_prefix(a) {
            f(false, out);
            tpl = after;
        } else if !b.is_empty() && rest.starts_with(b) {
            f(true, out);
            tpl = &rest[b.len()..];
        } else {
            out.push('{');
            tpl = &rest[1..];
        }
    }
    out.push_str(tpl);
}

/// A localized entry's value from the record `data`, in the hour cycle
/// `cycle` forces; `None` where [`super::formatting`] would refuse.
pub(super) fn formatting(
    f: Stdlib,
    args: &[Value],
    data: &str,
    cycle: Option<&str>,
) -> Option<Value> {
    use Field as F;
    let mut r = Record {
        rest: data.split('\u{1e}'),
        parsed: 0,
        fields: [""; FIELD_COUNT],
    };
    let num = |i: usize| args.get(i).and_then(Value::as_number);
    let style = |i: usize| args.get(i).and_then(Value::as_str);
    let mut out = String::new();
    match f {
        Stdlib::FormatTime => {
            let two_digit = match style(2)? {
                "short" => false,
                "2-digit" => true,
                _ => return None,
            };
            if let Some(w) = wall_ms(num(0)?, num(1)?) {
                write_time(&mut r, w, cycle, two_digit, &mut out);
            }
        }
        Stdlib::FormatDate => {
            let pair = match style(2)? {
                "medium" => (F::Medium, F::MediumNames),
                "month-year" => (F::MonthYear, F::MonthYearNames),
                "month-day" => (F::MonthDay, F::MonthDayNames),
                "iso" => return super::format_date(args),
                _ => return None,
            };
            if let Some(w) = super::date_wall(args.first()?, num(1)?) {
                write_date(&mut r, w, pair, &mut out);
            }
        }
        Stdlib::FormatDay => {
            let mode = style(3)?;
            if !matches!(mode, "day" | "day-time" | "list" | "section") {
                return None;
            }
            return Some(day(&mut r, num(0)?, num(1)?, num(2)?, mode, cycle));
        }
        Stdlib::FormatNumber => {
            let (n, s) = (num(0)?, style(1)?);
            match (s, num(2)) {
                ("compact", _) => compact(&mut r, n, &mut out),
                ("decimal", Some(d)) => {
                    let d = super::digits(d, 100)? as usize;
                    styled(&mut r, n, "decimal", "", Some(d), &mut out)?;
                }
                _ => styled(&mut r, n, s, style(2).unwrap_or(""), None, &mut out)?,
            }
        }
        _ => return None,
    }
    Some(Value::str(&out))
}

fn take_symbols<'a>(it: &mut impl Iterator<Item = &'a str>) -> Option<Symbols<'a>> {
    Some((it.next()?, it.next()?, it.next()?))
}

fn styled(
    r: &mut Record<'_>,
    n: f64,
    style: &str,
    code: &str,
    exact_digits: Option<usize>,
    out: &mut String,
) -> Option<()> {
    let (pair, symbol, min, max, shift, symbols) = match style {
        "decimal" => {
            let (min, max) = exact_digits.map_or((0, 3), |d| (d, d));
            let s = r.symbols();
            (r.get(Field::DecimalStyle), None, min, max, 0, s)
        }
        "percent" => {
            let pct = r.get(Field::Percent);
            let syms = take_symbols(&mut pct.split('\u{1f}').skip(2))?;
            (pct, Some(""), 0, 0, 2, syms)
        }
        "currency" => {
            let i = CURRENCIES.iter().position(|c| c.0 == code)?;
            let mut item = r.item(Field::Currencies, i).split('\u{1d}');
            let (template, symbol, s) = (item.next()?, item.next()?, take_symbols(&mut item)?);
            let pair = r.item(Field::CurrencyTemplates, template.parse().ok()?);
            let digits = CURRENCIES[i].2 as usize;
            (pair, Some(symbol), digits, digits, 0, s)
        }
        _ => return None,
    };
    if !n.is_finite() {
        return Some(());
    }
    let (digit_map, tpl) = (r.digits(), Record::signed(pair, n.is_sign_negative()));
    let sym_tag = if symbol.is_some() { "{¤}" } else { "" };
    let mut decimal = Decimal::EMPTY;
    let (int, frac) = decimal.rounded(n, shift, min, max);
    out.reserve((int.len() + frac.len()) * digit_map[0].len().max(1) + 16);
    write_pair(tpl, "{#}", sym_tag, out, |is_sym, out| {
        if is_sym {
            out.push_str(symbol.unwrap_or(""));
        } else {
            Record::write_body_in(&digit_map, int, frac, 1, symbols, out);
        }
    });
    Some(())
}

fn compact(r: &mut Record<'_>, n: f64, out: &mut String) {
    if !n.is_finite() {
        return;
    }
    let mut decimal = Decimal::EMPTY;
    let (int_len, digits) = decimal.shortest(n);
    // Magnitudes above the table use the last entry.
    let (magnitude, entry) = r
        .get(Field::Compact)
        .split('\u{1f}')
        .take(int_len)
        .enumerate()
        .last()
        .unwrap_or((0, ""));
    let mut parts = entry.split('\u{1d}');
    let shown: Option<usize> = parts.next().and_then(|z| z.parse().ok());
    let moved = shown.map_or(0, |z| (magnitude + 1).saturating_sub(z));
    let cut = int_len - moved;
    let (int, kept) = compact_parts(digits, cut);
    let template = match shown {
        Some(_) => {
            let (other, cat) = (parts.next().unwrap_or("{#}"), category(r, int, kept));
            parts.find_map(|p| p.strip_prefix(cat)).unwrap_or(other)
        }
        None => "{#}",
    };
    let (digit_map, symbols) = (r.digits(), r.symbols());
    let outer = if n < 0.0 {
        Record::signed(r.get(Field::DecimalStyle), true)
    } else {
        "{#}"
    };
    out.reserve((int.len() + kept.len()) * digit_map[0].len().max(1) + 16);
    write_pair(outer, "{#}", "", out, |_, out| {
        write_pair(template, "{#}", "", out, |_, out| {
            Record::write_body_in(&digit_map, int, kept, 2, symbols, out);
        });
    });
}

fn category(r: &mut Record<'_>, int: &[u8], kept: &[u8]) -> char {
    let mut tables = r.get(Field::Plurals).split('\u{1f}');
    let (whole, tenths) = (tables.next().unwrap_or(""), tables.next().unwrap_or(""));
    let val = |ds: &[u8]| {
        ds.iter()
            .fold(0usize, |v, &d| v * 10 + usize::from(d - b'0'))
    };
    let letter = match kept.first() {
        Some(&d) => tenths
            .as_bytes()
            .get(val(&int[int.len().saturating_sub(1)..]) * 10 + usize::from(d - b'0') - 10),
        None => {
            let last = val(&int[int.len().saturating_sub(3)..]);
            let i = if int.len() <= 3 && last < 200 {
                last
            } else {
                100 + last % 100
            };
            whole.as_bytes().get(i)
        }
    };
    letter.map_or('x', |&b| char::from(b))
}

fn fill_into(
    digits: &Digits<'_>,
    mut rest: &str,
    wall: f64,
    names: &str,
    periods: &str,
    out: &mut String,
) {
    let days = day_index(wall);
    let (year, month, day) = civil(days);
    #[cfg(not(exact_core_no_std))]
    let rem = wall.rem_euclid(86_400_000.0);
    #[cfg(exact_core_no_std)]
    let rem = {
        let r = libm::fmod(wall, 86_400_000.0);
        if r < 0.0 {
            r + 86_400_000.0
        } else {
            r
        }
    };
    let minutes = if rem >= 86_400_000.0 {
        0
    } else {
        (rem / 60_000.0) as u32
    };
    let (hour, minute) = (minutes / 60, minutes % 60);
    out.reserve(rest.len() + 16);
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        let field = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        match field {
            "y" => push_u32(digits, year as u32, 1, out),
            "yy" => push_u32(digits, year.rem_euclid(100) as u32, 2, out),
            "M" | "MM" => push_u32(digits, month, field.len(), out),
            "d" | "dd" => push_u32(digits, day, field.len(), out),
            "h" | "hh" => push_u32(digits, (hour + 11) % 12 + 1, field.len(), out),
            "H" | "HH" => push_u32(digits, hour, field.len(), out),
            "K" | "KK" => push_u32(digits, hour % 12, field.len(), out),
            "k" | "kk" => push_u32(digits, (hour + 23) % 24 + 1, field.len(), out),
            "m" | "mm" => push_u32(digits, minute, field.len(), out),
            "N" => out.push_str(names.split('\u{1f}').nth(month as usize - 1).unwrap_or("")),
            "E" => {
                let idx = 12 + (days + 4).rem_euclid(7) as usize;
                out.push_str(names.split('\u{1f}').nth(idx).unwrap_or(""));
            }
            "a" => out.push_str(
                periods
                    .split('\u{1f}')
                    .filter_map(|p| p.split_once('\u{1d}'))
                    .take_while(|(from, _)| from.parse::<u32>().is_ok_and(|from| from <= minutes))
                    .last()
                    .map_or("", |(_, name)| name),
            ),
            other => write!(out, "{{{other}}}").unwrap(),
        }
    }
    out.push_str(rest);
}

fn write_date(r: &mut Record<'_>, wall: f64, (t, n): (Field, Field), out: &mut String) {
    let (digits, tpl, names) = (r.digits(), r.get(t), r.get(n));
    fill_into(&digits, tpl, wall, names, "", out);
}

fn write_time(r: &mut Record<'_>, wall: f64, cycle: Option<&str>, two: bool, out: &mut String) {
    use Field as F;
    let (t, p) = match (cycle, two) {
        (Some("h12"), false) => (F::Time12, F::Time12Periods),
        (Some("h23"), false) => (F::Time23, F::Time23Periods),
        (_, false) => (F::Time, F::TimePeriods),
        (Some("h12"), true) => (F::Time2Digit12, F::Time2Digit12Periods),
        (Some("h23"), true) => (F::Time2Digit23, F::Time2Digit23Periods),
        (_, true) => (F::Time2Digit, F::Time2DigitPeriods),
    };
    let (digits, tpl, periods) = (r.digits(), r.get(t), r.get(p));
    fill_into(&digits, tpl, wall, "", periods, out);
}

fn day(
    r: &mut Record<'_>,
    then: f64,
    now: f64,
    offset: f64,
    mode: &str,
    cycle: Option<&str>,
) -> Value {
    use Field as F;
    let (Some(wall), Some(today)) = (wall_ms(then, offset), wall_ms(now, offset)) else {
        return Value::str("");
    };
    let (days, today_days) = (day_index(wall), day_index(today));
    let (apart, wd) = (days - today_days, (days + 4).rem_euclid(7) as usize);
    let mut out = String::new();
    if mode == "section" {
        match apart {
            0 => return Value::str(r.item(F::Days, 0)),
            -1 => return Value::str(r.item(F::Days, 1)),
            1 => return Value::str(r.item(F::Days, 2)),
            -6..=6 => return Value::str(r.item(F::WeekdayLabels, wd)),
            _ if civil(days).0 == civil(today_days).0 => {
                write_date(r, wall, (F::WeekdayDate, F::WeekdayDateNames), &mut out)
            }
            _ => write_date(r, wall, (F::WeekdayYear, F::WeekdayYearNames), &mut out),
        }
        return Value::str(&out);
    }
    if mode == "list" {
        match apart {
            0 => write_time(r, wall, cycle, false, &mut out),
            -1 => return Value::str(r.item(F::Days, 1)),
            -6..=-2 => return Value::str(r.item(F::Weekdays, wd)),
            _ => write_date(r, wall, (F::Short, F::ShortNames), &mut out),
        }
        return Value::str(&out);
    }
    let write_day = |r: &mut Record<'_>, out: &mut String| match apart {
        0 => out.push_str(r.item(F::Days, 0)),
        -1 => out.push_str(r.item(F::Days, 1)),
        1 => out.push_str(r.item(F::Days, 2)),
        _ => write_date(r, wall, (F::Medium, F::MediumNames), out),
    };
    if mode == "day" {
        write_day(r, &mut out);
    } else {
        write_pair(r.get(F::DateTime), "{T}", "{D}", &mut out, |is_day, out| {
            if is_day {
                write_day(r, out)
            } else {
                write_time(r, wall, cycle, false, out)
            }
        });
    }
    Value::str(&out)
}
