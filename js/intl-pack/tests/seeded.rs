//! Seeded W1 cross-platform parity, `-u-ca-` calendar, IANA time-zone, pruning,
//! and W10 formatter-cache cost-law tests for `exact-js-intl-catalogue` + `exact-js-intl-collator`
//! (LLP 1198 D4, Step 3b).

use exact_js_intl_catalogue::{
    CurrencyDisplay, DateTimeOptions, IntlCatalogue, ListKind, ListWidth, NumberNotation,
    NumberOptions, NumberStyle, PluralKind, RelativeNumeric, RelativeUnit, RelativeWidth,
    RoundingMode, StyleLength, TrailingZeroDisplay,
};
use exact_js_intl_collator::{CollatorCatalogue, CollatorOptions, CollatorSensitivity};
use exact_js_intl_pack::{pack_base, pack_collator, PackFilter};
use std::cmp::Ordering;

#[test]
fn seeded_all_locales_and_pruned_assets_drive_one_unchanged_catalogue() {
    let all_blob = pack_base(&PackFilter::default()).expect("pack all-locales icu.postcard");
    let pruned_blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US pruned icu.postcard");
    let collator_all = pack_collator(None).expect("pack all-locales icu-collator.postcard");
    let collator_en = pack_collator(Some(&["en-US"])).expect("pack en-US icu-collator.postcard");

    // Pruned en-US assets must be dramatically smaller than all-locales assets.
    assert!(
        pruned_blob.len() * 4 < all_blob.len(),
        "expected en-US pruned ({}) to be <25% of all-locales ({})",
        pruned_blob.len(),
        all_blob.len()
    );
    assert!(
        collator_en.len() * 4 < collator_all.len(),
        "expected en-US collator ({}) to be <25% of all-locales ({})",
        collator_en.len(),
        collator_all.len()
    );

    let mut all_cat = IntlCatalogue::from_postcard(&all_blob).unwrap();
    let mut pruned_cat = IntlCatalogue::from_postcard(&pruned_blob).unwrap();

    // 1. Decimal, compact, currency, percent across locales
    let dec_opts = NumberOptions {
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..Default::default()
    };
    let en_dec = all_cat.format_number("en-US", &dec_opts, 1234.5).unwrap();
    let de_dec = all_cat.format_number("de-DE", &dec_opts, 1234.5).unwrap();
    assert_eq!(en_dec, "1,234.50");
    assert_eq!(de_dec, "1.234,50");
    assert_eq!(
        pruned_cat
            .format_number("en-US", &dec_opts, 1234.5)
            .unwrap(),
        en_dec
    );

    let compact = NumberOptions {
        notation: NumberNotation::CompactShort,
        ..Default::default()
    };
    assert_eq!(
        all_cat.format_number("en-US", &compact, 12_300.0).unwrap(),
        "12K"
    );
    // ECMA-402 compact parity (Apple Foundation Hermes erroneously produced "9,274,743").
    assert_eq!(
        all_cat
            .format_number("en-US", &compact, 9_274_743.0)
            .unwrap(),
        "9.3M"
    );
    assert!(all_cat
        .format_number("de-DE", &compact, 12_300.0)
        .unwrap()
        .contains("12"));

    let usd = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Symbol,
        },
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..Default::default()
    };
    let en_usd = all_cat.format_number("en-US", &usd, 1234.56).unwrap();
    assert!(
        en_usd.contains("$") && en_usd.contains("1,234.56"),
        "got {en_usd}"
    );
    assert_eq!(
        pruned_cat.format_number("en-US", &usd, 1234.56).unwrap(),
        en_usd
    );
    // ECMA-402 halfExpand parity (Apple Foundation Hermes erroneously produced "$0.82").
    assert_eq!(
        all_cat.format_number("en-US", &usd, 0.825).unwrap(),
        "$0.83"
    );

    let eur = NumberOptions {
        style: NumberStyle::Currency {
            code: "EUR".into(),
            display: CurrencyDisplay::Symbol,
        },
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..Default::default()
    };
    let de_eur = all_cat.format_number("de-DE", &eur, 1234.56).unwrap();
    assert!(
        de_eur.contains("€") && de_eur.contains("1.234,56"),
        "got {de_eur}"
    );

    let auto = NumberOptions {
        min_fraction_digits: Some(2),
        ..Default::default()
    };
    assert_eq!(all_cat.format_number("en-US", &auto, 2.0).unwrap(), "2.00");
    let builds = all_cat.formatter_builds();
    let strip = NumberOptions {
        trailing_zero_display: TrailingZeroDisplay::StripIfInteger,
        ..auto
    };
    for (value, expected) in [
        (2.0, "2"),
        (2.5, "2.50"),
        (2.0001, "2"),
        (1234.0, "1,234"),
        (-0.0001, "-0"),
    ] {
        assert_eq!(
            all_cat.format_number("en-US", &strip, value).unwrap(),
            expected,
            "stripIfInteger for {value}"
        );
    }
    assert_eq!(
        all_cat.formatter_builds(),
        builds,
        "trailingZeroDisplay must stay out of the formatter cache key"
    );
    assert_eq!(all_cat.format_number("de-DE", &strip, 2.0).unwrap(), "2");
    assert_eq!(pruned_cat.format_number("en-US", &strip, 2.0).unwrap(), "2");
    let strip_percent = NumberOptions {
        style: NumberStyle::Percent,
        ..strip
    };
    assert_eq!(
        all_cat.format_number("en-US", &strip_percent, 2.0).unwrap(),
        "200%"
    );
    assert_eq!(
        all_cat
            .format_number("en-US", &strip_percent, 0.025)
            .unwrap(),
        "2.50%"
    );

    // Percent scaling (×100 before rounding) and independent compact + currency/percent notation
    let pct_default = NumberOptions {
        style: NumberStyle::Percent,
        ..Default::default()
    };
    assert_eq!(
        all_cat.format_number("en-US", &pct_default, 0.5).unwrap(),
        "50%"
    );
    assert_eq!(
        all_cat
            .format_number("en-US", &pct_default, -0.1234)
            .unwrap(),
        "-12%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &pct_default, 0.14).unwrap(),
        "14%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &pct_default, 0.005).unwrap(),
        "1%"
    );
    let pct_frac = NumberOptions {
        style: NumberStyle::Percent,
        min_fraction_digits: Some(1),
        max_fraction_digits: Some(2),
        ..Default::default()
    };
    assert_eq!(
        all_cat.format_number("en-US", &pct_frac, 0.5).unwrap(),
        "50.0%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &pct_frac, -0.1234).unwrap(),
        "-12.34%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &pct_frac, 0.005).unwrap(),
        "0.5%"
    );
    let compact_usd = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Symbol,
        },
        notation: NumberNotation::CompactShort,
        ..Default::default()
    };
    assert_eq!(
        all_cat
            .format_number("en-US", &compact_usd, 1200.0)
            .unwrap(),
        "$1.2K"
    );
    assert_eq!(
        all_cat
            .format_number("en-US", &compact_usd, -1200.0)
            .unwrap(),
        "-$1.2K"
    );
    let compact_usd_code = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Code,
        },
        notation: NumberNotation::CompactShort,
        ..Default::default()
    };
    assert_eq!(
        all_cat
            .format_number("en-US", &compact_usd_code, 1200.0)
            .unwrap(),
        "USD\u{a0}1.2K"
    );
    let compact_pct = NumberOptions {
        style: NumberStyle::Percent,
        notation: NumberNotation::CompactShort,
        ..Default::default()
    };
    assert_eq!(
        all_cat.format_number("en-US", &compact_pct, 12.0).unwrap(),
        "1.2K%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &compact_pct, -12.0).unwrap(),
        "-1.2K%"
    );
    assert_eq!(
        all_cat.format_number("en-US", &compact_pct, 0.5).unwrap(),
        "50%"
    );
    let compact_pct_long = NumberOptions {
        style: NumberStyle::Percent,
        notation: NumberNotation::CompactLong,
        ..Default::default()
    };
    assert_eq!(
        all_cat
            .format_number("en-US", &compact_pct_long, 12.0)
            .unwrap(),
        "1.2 thousand%"
    );
    assert_eq!(
        pruned_cat
            .format_number("en-US", &compact_usd, 1200.0)
            .unwrap(),
        "$1.2K"
    );
    assert_eq!(
        pruned_cat
            .format_number("en-US", &compact_pct, 12.0)
            .unwrap(),
        "1.2K%"
    );

    // A compact exponent depends on the locale and can change after rounding.
    for (locale, mode, value, expected) in [
        ("ja-JP", RoundingMode::Ceil, 12_345.0, "1.3万"),
        ("en-US", RoundingMode::Ceil, 999_999.01, "1M"),
        ("en-US", RoundingMode::HalfExpand, 1250.0, "1.3K"),
        ("en-US", RoundingMode::HalfEven, 1250.0, "1.2K"),
        ("en-US", RoundingMode::Floor, -999.01, "-1K"),
        ("en-US", RoundingMode::Floor, 0.00129, "0.0012"),
    ] {
        let options = NumberOptions {
            rounding_mode: mode,
            ..compact.clone()
        };
        assert_eq!(
            all_cat.format_number(locale, &options, value).unwrap(),
            expected
        );
    }
    let floor_percent = NumberOptions {
        rounding_mode: RoundingMode::Floor,
        ..compact_pct
    };
    assert_eq!(
        all_cat
            .format_number("en-US", &floor_percent, -12.34)
            .unwrap(),
        "-1.3K%"
    );
    let ceil_usd = NumberOptions {
        rounding_mode: RoundingMode::Ceil,
        ..compact_usd
    };
    assert_eq!(
        all_cat.format_number("en-US", &ceil_usd, 1234.0).unwrap(),
        "$1.3K"
    );
    let padded = NumberOptions {
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..ceil_usd
    };
    assert_eq!(
        all_cat.format_number("en-US", &padded, 1299.0).unwrap(),
        "$1.30K"
    );
    let long = NumberOptions {
        style: NumberStyle::Decimal,
        notation: NumberNotation::CompactLong,
        ..padded
    };
    assert_eq!(
        all_cat.format_number("fr-FR", &long, 1000.0).unwrap(),
        "mille"
    );
    assert_eq!(
        all_cat.format_number("en-US", &long, 1000.0).unwrap(),
        "1.00 thousand"
    );

    // 2. DateTimeFormat: IANA time zones (EST vs EDT DST transition) + -u-ca- calendars
    // 2025-01-15T17:30:00Z -> 12:30 PM EST in America/New_York
    let winter_ms = 1_736_962_200_000i64;
    // 2025-07-15T17:30:00Z -> 1:30 PM EDT in America/New_York
    let summer_ms = 1_752_600_600_000i64;
    let ny_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Short),
        time_zone: Some("America/New_York".into()),
        ..Default::default()
    };
    let ny_winter = all_cat
        .format_datetime("en-US", &ny_opts, winter_ms)
        .unwrap();
    let ny_summer = all_cat
        .format_datetime("en-US", &ny_opts, summer_ms)
        .unwrap();
    assert!(
        ny_winter.contains("12:30") && ny_winter.contains("EST"),
        "winter: {ny_winter}"
    );
    assert!(
        ny_summer.contains("1:30") && ny_summer.contains("EDT"),
        "summer: {ny_summer}"
    );
    assert_eq!(
        pruned_cat
            .format_datetime("en-US", &ny_opts, winter_ms)
            .unwrap(),
        ny_winter
    );
    let tokyo_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Short),
        time_zone: Some("Asia/Tokyo".into()),
        ..Default::default()
    };
    let jp_tokyo = all_cat
        .format_datetime("ja-JP", &tokyo_opts, winter_ms)
        .unwrap();
    assert!(
        jp_tokyo.contains("2:30") && jp_tokyo.contains("JST"),
        "tokyo: {jp_tokyo}"
    );
    let en_tokyo = all_cat
        .format_datetime("en-US", &tokyo_opts, winter_ms)
        .unwrap();
    assert!(
        en_tokyo.contains("2:30") && (en_tokyo.contains("GMT+9") || en_tokyo.contains("JST")),
        "en tokyo: {en_tokyo}"
    );

    // Non-Gregorian calendars reachable via CLDR default (`th` -> Buddhist) and `-u-ca-` extension
    let date_only = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_zone: Some("UTC".into()),
        ..Default::default()
    };
    let th_buddhist = all_cat
        .format_datetime("th", &date_only, winter_ms)
        .unwrap();
    assert!(
        th_buddhist.contains("2568"),
        "th Buddhist year expected 2568, got {th_buddhist}"
    );
    let jp_era = all_cat
        .format_datetime("en-US-u-ca-japanese", &date_only, winter_ms)
        .unwrap();
    assert!(
        jp_era.contains("Reiwa") || jp_era.contains("7"),
        "Japanese era: {jp_era}"
    );
    let fa_persian = all_cat
        .format_datetime("fa", &date_only, winter_ms)
        .unwrap();
    assert!(
        !fa_persian.is_empty(),
        "Persian calendar formatted: {fa_persian}"
    );

    // 3. PluralRules, ListFormat, RelativeTimeFormat, CaseMapper
    assert_eq!(
        all_cat
            .select_plural("en-US", PluralKind::Cardinal, 1.0)
            .unwrap(),
        "one"
    );
    assert_eq!(
        all_cat
            .select_plural("en-US", PluralKind::Cardinal, 2.0)
            .unwrap(),
        "other"
    );
    assert_eq!(
        all_cat
            .select_plural("pl", PluralKind::Cardinal, 3.0)
            .unwrap(),
        "few"
    );

    let en_list = all_cat
        .format_list(
            "en-US",
            ListKind::Conjunction,
            ListWidth::Long,
            &["a", "b", "c"],
        )
        .unwrap();
    assert_eq!(en_list, "a, b, and c");
    let de_list = all_cat
        .format_list(
            "de-DE",
            ListKind::Conjunction,
            ListWidth::Long,
            &["a", "b", "c"],
        )
        .unwrap();
    assert_eq!(de_list, "a, b und c");

    let rel = all_cat
        .format_relative_time(
            "en-US",
            RelativeUnit::Day,
            RelativeWidth::Long,
            RelativeNumeric::Always,
            2.0,
        )
        .unwrap();
    assert_eq!(rel, "in 2 days");

    // Turkish locale case mapping differs from English (`i` -> `İ`)
    assert_eq!(all_cat.to_locale_upper_case("tr", "i").unwrap(), "İ");
    assert_eq!(all_cat.to_locale_upper_case("en-US", "i").unwrap(), "I");

    // 4. Separate opt-in Collator crate reading icu-collator.postcard
    let mut coll = CollatorCatalogue::from_postcard(&collator_all).unwrap();
    let num_opts = CollatorOptions {
        sensitivity: CollatorSensitivity::Variant,
        numeric: true,
    };
    assert_eq!(
        coll.compare("en-US", &num_opts, "item2", "item10").unwrap(),
        Ordering::Less
    );
    // Swedish sorts 'ö' AFTER 'z', whereas English sorts 'ö' with 'o' (before 'z')!
    let base_opts = CollatorOptions::default();
    assert_eq!(
        coll.compare("sv", &base_opts, "ö", "z").unwrap(),
        Ordering::Greater
    );
    assert_eq!(
        coll.compare("en-US", &base_opts, "ö", "z").unwrap(),
        Ordering::Less
    );
}

/// W10 counted cost law: 50 and 500 repeated calls with identical `(locale, options)`
/// trigger 0 formatter rebuilds across both `IntlCatalogue` and `CollatorCatalogue`.
#[test]
fn w10_formatter_cache_zero_rebuilds_at_50_and_500_calls() {
    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let coll_blob = pack_collator(Some(&["en-US"])).unwrap();

    let mut cat = IntlCatalogue::from_postcard(&blob).unwrap();
    let mut coll = CollatorCatalogue::from_postcard(&coll_blob).unwrap();

    let num_opts = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Symbol,
        },
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(2),
        ..Default::default()
    };
    let dt_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Short),
        time_zone: Some("America/Los_Angeles".into()),
        ..Default::default()
    };
    let tokyo = DateTimeOptions {
        time_zone: Some("Asia/Tokyo".into()),
        ..dt_opts.clone()
    };
    let coll_opts = CollatorOptions {
        sensitivity: CollatorSensitivity::Base,
        numeric: true,
    };

    for n in [50usize, 500usize] {
        for i in 0..n {
            let value = 100.0 + i as f64;
            let text = cat.format_number("en-US", &num_opts, value).unwrap();
            let parts = cat.format_number_parts("en-US", &num_opts, value).unwrap();
            assert_eq!(parts.into_iter().map(|p| p.value).collect::<String>(), text);
            let ms = 1_736_962_200_000 + (i as i64) * 60_000;
            let text = cat.format_datetime("en-US", &dt_opts, ms).unwrap();
            let parts = cat.format_datetime_parts("en-US", &dt_opts, ms).unwrap();
            assert_eq!(parts.into_iter().map(|p| p.value).collect::<String>(), text);
            let (pattern, zone) = cat.resolve_datetime_options("en-US", &tokyo).unwrap();
            assert_eq!((pattern.hour_cycle, zone), (Some("h12"), "Asia/Tokyo"));
            let _ = coll.compare("en-US", &coll_opts, "a2", "a10").unwrap();
        }
        let floor = NumberOptions {
            rounding_mode: RoundingMode::Floor,
            ..num_opts.clone()
        };
        assert_eq!(cat.format_number("en-US", &floor, 1.239).unwrap(), "$1.23");
        assert_eq!(
            cat.formatter_builds(),
            2,
            "W10: expected exactly 2 cached formatter builds after {n} calls (0 rebuilds)"
        );
        assert_eq!(
            coll.formatter_builds(),
            1,
            "W10: expected exactly 1 cached collator build after {n} calls (0 rebuilds)"
        );
    }
}

#[test]
fn seeded_catalogue_ecma402_defaults_nonfinite_affixes_and_bounded_caches() {
    use exact_js_intl_catalogue::MAX_FORMATTER_CACHE_ENTRIES;

    let blob = pack_base(&PackFilter::default()).unwrap();
    let coll_blob = pack_collator(None).unwrap();
    let mut cat = IntlCatalogue::from_postcard(&blob).unwrap();
    let mut coll = CollatorCatalogue::from_postcard(&coll_blob).unwrap();

    // 1. PluralRules.select returns "other" for NaN and ±Infinity (ECMA-402 §16.5.2).
    for non_finite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            cat.select_plural("en-US", PluralKind::Cardinal, non_finite)
                .unwrap(),
            "other"
        );
        assert_eq!(
            cat.select_plural("en-US", PluralKind::Ordinal, non_finite)
                .unwrap(),
            "other"
        );
    }
    assert!(cat
        .select_plural("not a locale!!!", PluralKind::Cardinal, f64::NAN)
        .is_err());

    // 2. Default decimal maximumFractionDigits = 3 (ECMA-402 §15.1.3), and min > 3 raises max.
    assert_eq!(
        cat.format_number("en-US", &NumberOptions::default(), 1.23456)
            .unwrap(),
        "1.235"
    );
    let min4 = NumberOptions {
        min_fraction_digits: Some(4),
        ..Default::default()
    };
    assert_eq!(
        cat.format_number("en-US", &min4, 1.23456).unwrap(),
        "1.2346"
    );

    // Currency defaults follow the minor unit. Explicit limits apply to the same cached formatter.
    for (locale, code, value, mode, max, expected) in [
        ("en-US", "USD", 0.825, RoundingMode::HalfEven, None, "$0.82"),
        ("en-US", "USD", 1.1, RoundingMode::Ceil, Some(0), "$2"),
        (
            "en-US",
            "USD",
            1.2399,
            RoundingMode::Trunc,
            Some(3),
            "$1.239",
        ),
        ("en-US", "JPY", 1.9, RoundingMode::Floor, None, "¥1"),
        (
            "en-US",
            "KWD",
            1.2341,
            RoundingMode::Ceil,
            None,
            "KWD\u{a0}1.235",
        ),
        (
            "de-DE",
            "EUR",
            -1.231,
            RoundingMode::Floor,
            None,
            "-1,24\u{a0}€",
        ),
    ] {
        let options = NumberOptions {
            style: NumberStyle::Currency {
                code: code.into(),
                display: CurrencyDisplay::Symbol,
            },
            max_fraction_digits: max,
            rounding_mode: mode,
            ..Default::default()
        };
        assert_eq!(
            cat.format_number(locale, &options, value).unwrap(),
            expected
        );
    }

    // 3. Non-finite values validate locale/options AND preserve currency/percent affixes.
    let usd = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Symbol,
        },
        ..Default::default()
    };
    assert_eq!(
        cat.format_number("en-US", &usd, f64::INFINITY).unwrap(),
        "$∞"
    );
    assert_eq!(
        cat.format_number("en-US", &usd, f64::NEG_INFINITY).unwrap(),
        "-$∞"
    );
    assert_eq!(cat.format_number("en-US", &usd, f64::NAN).unwrap(), "$NaN");
    let pct = NumberOptions {
        style: NumberStyle::Percent,
        ..Default::default()
    };
    assert_eq!(
        cat.format_number("en-US", &pct, f64::INFINITY).unwrap(),
        "∞%"
    );
    assert_eq!(
        cat.format_number("en-US", &pct, f64::NEG_INFINITY).unwrap(),
        "-∞%"
    );
    assert_eq!(cat.format_number("en-US", &pct, f64::NAN).unwrap(), "NaN%");
    assert!(cat
        .format_number("bad locale!!!", &usd, f64::INFINITY)
        .is_err());
    let bad_currency = NumberOptions {
        style: NumberStyle::Currency {
            code: "NOPE".into(),
            display: CurrencyDisplay::Symbol,
        },
        ..Default::default()
    };
    assert!(cat
        .format_number("en-US", &bad_currency, f64::INFINITY)
        .is_err());

    // The percent pattern can use a different minus sign from the decimal pattern.
    let parts = cat.format_number_parts("ps-AF", &pct, -0.125).unwrap();
    assert_eq!(
        parts.iter().map(|p| p.part_type).collect::<Vec<_>>(),
        ["literal", "minusSign", "integer", "percentSign"]
    );

    // 4. Private-use extensions collapse to one cache entry, and distinct locales/options
    //    never exceed MAX_FORMATTER_CACHE_ENTRIES in either IntlCatalogue or CollatorCatalogue.
    let before_builds = cat.formatter_builds();
    for i in 0..100 {
        let tag = format!("en-US-x-v{i}");
        let _ = cat
            .format_number(&tag, &NumberOptions::default(), i as f64)
            .unwrap();
        let _ = coll
            .compare(&tag, &CollatorOptions::default(), "a", "b")
            .unwrap();
    }
    assert_eq!(
        cat.formatter_builds(),
        before_builds,
        "en-US-x-* must reuse the already-cached canonical en-US decimal formatter"
    );
    assert_eq!(coll.cache_len(), 1);

    // Force > MAX_FORMATTER_CACHE_ENTRIES distinct valid keys (unique 2-letter language/region pairs).
    let regions = [
        "US", "GB", "CA", "AU", "NZ", "IE", "ZA", "IN", "SG", "PH", "DE", "FR", "ES", "IT", "NL",
        "BE", "AT", "CH", "SE", "NO", "DK", "FI", "PL", "CZ", "PT", "BR", "MX", "AR", "CL", "CO",
        "JP", "KR", "TW", "HK", "CN", "TH", "VN", "ID", "MY", "TR", "SA", "AE", "EG", "IL", "GR",
        "RO", "HU", "BG", "HR", "SK", "SI", "LT", "LV", "EE", "UA", "RS", "IS", "LU", "MT", "CY",
        "PE", "EC", "UY", "PY", "BO", "CR", "PA", "DO", "GT", "HN",
    ];
    for reg in regions {
        let tag = format!("en-{reg}");
        let _ = cat
            .format_number(&tag, &NumberOptions::default(), 1.5)
            .unwrap();
        let _ = coll
            .compare(&tag, &CollatorOptions::default(), "a", "b")
            .unwrap();
    }
    assert!(
        cat.cache_len().0 <= MAX_FORMATTER_CACHE_ENTRIES,
        "number formatter cache {} exceeded cap {}",
        cat.cache_len().0,
        MAX_FORMATTER_CACHE_ENTRIES
    );
    assert!(
        coll.cache_len() <= MAX_FORMATTER_CACHE_ENTRIES,
        "collator cache {} exceeded cap {}",
        coll.cache_len(),
        MAX_FORMATTER_CACHE_ENTRIES
    );
}
