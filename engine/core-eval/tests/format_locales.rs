//! Multi-locale formatter parity against Intl (LLP 1054.000.003 D6, LLP 1230 D8).
use exact_core_eval::format::formatting;
use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, Stdlib, TypeKind, Value};

fn plan(tags: &[&str]) -> Plan {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str(tags[0]));
    let locale = b.slot("#locale", string, init);
    let init = b.constant(&Value::str(tags[0]));
    let format = b.slot("#format", string, init);
    for tag in tags {
        b.locale(tag, false, &contract_lower::formats::record(tag), &[]);
    }
    b.set_locale(locale);
    b.set_format(format);
    b.finish().expect("a plan with format data")
}

fn rows() -> Vec<(String, Stdlib, Vec<Value>, String)> {
    let text = include_str!("format_locales.json");
    let file: serde_json::Value = serde_json::from_str(text).unwrap();
    file["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let args = row[2]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| match a {
                    serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap()),
                    serde_json::Value::String(s) if s == "-0" => Value::Number(-0.0),
                    serde_json::Value::String(s) => Value::str(s),
                    other => panic!("{other}"),
                })
                .collect();
            (
                row[0].as_str().unwrap().to_owned(),
                Stdlib::from_name(row[1].as_str().unwrap()).unwrap(),
                args,
                row[3].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_formatter_is_intl_s_in_each_locale() {
    let rows = rows();
    let mut tags: Vec<&str> = rows
        .iter()
        .map(|r| r.0.split(' ').next().unwrap())
        .collect();
    tags.dedup();
    let plan = plan(&tags);
    let mut wrong = Vec::new();
    for (locale, f, mut args, want) in rows.clone() {
        args.push(Value::str(&locale));
        let got = formatting(f, &args, &plan);
        if got != Some(Value::str(&want)) {
            wrong.push(format!(
                "{locale} {}{args:?}: {got:?}, Intl {want:?}",
                f.name()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} rows:\n{}",
        wrong.len(),
        rows.len(),
        wrong.join("\n")
    );
}

#[test]
fn day_keys_use_the_table_s_date_formats() {
    let tags = ["de", "fr", "ar-EG"];
    let plan = plan(&tags);
    for (key, midnight) in [
        ("2024-02-29", 1_709_164_800_000.0),
        ("0001-01-01", -62_135_596_800_000.0),
        ("9999-12-31", 253_402_214_400_000.0),
    ] {
        for tag in tags {
            for style in ["medium", "month-year", "iso"] {
                let want = formatting(
                    Stdlib::FormatDate,
                    &[
                        Value::Number(midnight),
                        Value::Number(0.0),
                        Value::str(style),
                        Value::str(tag),
                    ],
                    &plan,
                );
                assert_ne!(want, Some(Value::str("")));
                for offset in [-1080.0, 0.0, 1080.0] {
                    let got = formatting(
                        Stdlib::FormatDate,
                        &[
                            Value::str(key),
                            Value::Number(offset),
                            Value::str(style),
                            Value::str(tag),
                        ],
                        &plan,
                    );
                    assert_eq!(got, want, "{key} {tag} {style} {offset}");
                }
                for (key, offset) in [("1900-02-29", 0.0), (key, 1081.0)] {
                    assert_eq!(
                        formatting(
                            Stdlib::FormatDate,
                            &[
                                Value::str(key),
                                Value::Number(offset),
                                Value::str(style),
                                Value::str(tag),
                            ],
                            &plan,
                        ),
                        Some(Value::str("")),
                    );
                }
            }
        }
    }
}

#[test]
fn the_fixture_s_records_are_the_compiler_s() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("format_locales.json")).unwrap();
    let records = file["records"].as_object().unwrap();
    assert!(records.len() > 20);
    for (tag, record) in records {
        assert_eq!(
            record.as_str(),
            Some(contract_lower::formats::record(tag).as_str()),
            "{tag}"
        );
    }
}

#[test]
fn en_s_data_is_the_built_in_en_us() {
    let plan = plan(&["en", "de"]);
    let mut checked = 0;
    for (locale, f, args, _) in rows() {
        if locale != "en" || f == Stdlib::FormatTime {
            continue;
        }
        let mut with = args.clone();
        with.push(Value::str("en"));
        let mut without = args;
        without.push(Value::str(""));
        assert_eq!(
            formatting(f, &with, &plan),
            formatting(f, &without, &plan),
            "{} {with:?}",
            f.name()
        );
        checked += 1;
    }
    assert!(checked > 100);
}

#[test]
fn a_table_formats_as_its_nearest_listed_locale() {
    let record = contract_lower::formats::record;
    assert_eq!(record("tlh"), record("en"));
    assert_eq!(record("de-AT-x-private"), record("de-AT"));
    assert_ne!(record("de-CH"), record("de"));
    assert_eq!(record("DE-ch"), record("de-CH"));
    assert!(contract_lower::formats::records(["en", "en-US"]).is_none());
    assert!(contract_lower::formats::records(["en", "fr"]).is_some());
    let plan = plan(&["de", "de-u-ca-gregory", "de-u-hc-h12"]);
    let at = |locale: &str| {
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(1790000000000.0),
                Value::Number(0.0),
                Value::str("short"),
                Value::str(locale),
            ],
            &plan,
        )
    };
    assert_eq!(at("de"), Some(Value::str("14:13")));
    assert_eq!(at("de h12"), Some(Value::str("02:13 PM")));
    assert_eq!(at("de h11"), Some(Value::str("14:13")));
    assert_eq!(at("de-u-ca-gregory"), Some(Value::str("14:13")));
    assert_eq!(at("de-u-ca-gregory h12"), Some(Value::str("02:13 PM")));
    assert_eq!(at("de-u-hc-h12"), Some(Value::str("02:13 PM")));
    let tag = exact_plan::strings::format_tag;
    assert_eq!(
        tag("de-u-ca-gregory", "en-US-u-hc-h12"),
        "de-u-ca-gregory h12"
    );
    assert_eq!(tag("de-u-hc-h12", "en-US-u-hc-h23"), "de-u-hc-h12");
    assert_eq!(tag("de", "en-US-u-rg-gbzzzz-hc-h23"), "de h23");
    assert_eq!(tag("de", "de-DE-u-hc-h11"), "de");
    assert_eq!(at("fr"), None);
}

#[test]
fn tiny_negative_wall_times_wrap_to_midnight_not_hour_24() {
    let tags = ["en", "de", "ja"];
    let plan = plan(&tags);
    let tiny_neg = -1e-15_f64;
    assert_eq!(
        exact_stdlib::time::format_time(0.0, tiny_neg, false),
        "12:00 AM"
    );
    assert_eq!(
        exact_stdlib::time::format_time(0.0, tiny_neg, true),
        "12:00 AM"
    );
    assert_eq!(
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(0.0),
                Value::Number(tiny_neg),
                Value::str("short"),
                Value::str("en"),
            ],
            &plan,
        ),
        Some(Value::str("12:00 AM")),
    );
    assert_eq!(
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(0.0),
                Value::Number(tiny_neg),
                Value::str("short"),
                Value::str("de"),
            ],
            &plan,
        ),
        Some(Value::str("00:00")),
    );
    assert_eq!(
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(0.0),
                Value::Number(tiny_neg),
                Value::str("2-digit"),
                Value::str("ja"),
            ],
            &plan,
        ),
        Some(Value::str("00:00")),
    );
}

#[test]
fn number_formats_preserve_carries_even_ties_and_extreme_exponents() {
    let plan = plan(&["de", "ar-EG"]);
    let number = |n, style: &str, extra: Value, tag: &str| {
        let args = [Value::Number(n), Value::str(style), extra, Value::str(tag)];
        formatting(Stdlib::FormatNumber, &args, &plan).unwrap()
    };
    for (tag, prefix, zero) in [("de", "123.456,789", "0"), ("ar-EG", "١٢٣٬٤٥٦٫٧٨٩", "٠")]
    {
        let want = format!("{prefix}{}", zero.repeat(97));
        assert_eq!(
            number(123_456.789, "decimal", Value::Number(100.0), tag),
            Value::str(&want)
        );
    }
    let de_cases: &[(f64, &str, Option<&str>, &str)] = &[
        (999.9995, "decimal", None, "1.000"),
        (-999.9995, "decimal", None, "-1.000"),
        (-0.0, "decimal", None, "-0"),
        (0.0, "decimal", None, "0"),
        (9.995, "currency", Some("EUR"), "10,00\u{a0}€"),
        (1.005, "currency", Some("EUR"), "1,01\u{a0}€"),
        (0.995, "percent", None, "100\u{a0}%"),
        (f64::NAN, "decimal", None, ""),
        (f64::INFINITY, "currency", Some("EUR"), ""),
        (f64::NEG_INFINITY, "compact", None, ""),
    ];
    for &(n, style, extra, want) in de_cases {
        let got = number(n, style, Value::str(extra.unwrap_or("")), "de");
        assert_eq!(got, Value::str(want), "de {style} {n}");
    }
    for tag in ["", "de"] {
        let point = if tag.is_empty() { "." } else { "," };
        let compact = format!("0{point}{}5", "0".repeat(323));
        assert_eq!(
            number(f64::from_bits(1), "compact", Value::NONE, tag),
            Value::str(&compact)
        );
        let group = if tag.is_empty() { "," } else { "." };
        let large = format!(
            "179{group}769{group}313{group}486{group}231{group}570{}{}",
            format!("{group}000").repeat(97),
            point
        );
        assert_eq!(
            number(f64::MAX, "decimal", Value::Number(100.), tag),
            Value::str(&format!("{large}{}", "0".repeat(100)))
        );
    }
    for (n, decimal, compact) in [
        (1e-12, "0", "0,000000000001".to_owned()),
        (1e-300, "0", format!("0,{}1", "0".repeat(299))),
        (
            1e21,
            "1.000.000.000.000.000.000.000",
            "1.000.000.000\u{a0}Bio.".to_owned(),
        ),
        (
            1e25,
            "10.000.000.000.000.000.000.000.000",
            "10.000.000.000.000\u{a0}Bio.".to_owned(),
        ),
        (
            1469358899709795.25,
            "1.469.358.899.709.795,2",
            "1469\u{a0}Bio.".to_owned(),
        ),
        (0.1 + 0.2, "0,3", "0,3".to_owned()),
    ] {
        for (style, want) in [("decimal", decimal), ("compact", compact.as_str())] {
            assert_eq!(
                number(n, style, Value::NONE, "de"),
                Value::str(want),
                "{style} {n}"
            );
        }
    }
}

#[test]
fn locale_formatting_refuses_unknown_styles_currencies_and_handles_empty_record() {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str("empty"));
    let locale = b.slot("#locale", string, init);
    let init = b.constant(&Value::str("empty"));
    let format = b.slot("#format", string, init);
    b.locale("empty", false, "\u{1e}", &[]);
    b.locale("de", false, &contract_lower::formats::record("de"), &[]);
    b.set_locale(locale);
    b.set_format(format);
    let plan = b.finish().expect("plan");

    let zero = Value::Number(0.);
    let bad = Value::str("bogus");
    let de = Value::str("de");
    let empty = Value::str("empty");
    use Stdlib::*;
    let currency = [
        zero.clone(),
        Value::str("currency"),
        Value::str("ZZZ"),
        de.clone(),
    ];
    assert_eq!(formatting(FormatNumber, &currency, &plan), None);
    for f in [FormatDate, FormatTime, FormatDay] {
        let mut args = vec![zero.clone(); f.arity() - 2];
        args.extend([bad.clone(), de.clone()]);
        assert_eq!(formatting(f, &args, &plan), None);
    }
    for (style, want) in [("medium", ""), ("iso", "1970-01-01")] {
        let args = [zero.clone(), zero.clone(), Value::str(style), empty.clone()];
        assert_eq!(formatting(FormatDate, &args, &plan), Some(Value::str(want)));
    }
    let args = [
        Value::Number(1234.),
        Value::str("compact"),
        Value::str(""),
        empty,
    ];
    assert_eq!(
        formatting(FormatNumber, &args, &plan),
        Some(Value::str("1234"))
    );
}
