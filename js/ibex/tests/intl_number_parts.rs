#![cfg(feature = "intl")]
//! The carrier must preserve both the part boundaries and the formatted text.
//! Expectations come from Node, except that ECMA-402 PartitionNumberPattern
//! specifies `percentSign` even with compact notation.

use exact_js_api::{EngineConfig, JsEngine};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_intl_pack::{pack_base, PackFilter};
use exact_plan::Value;

const MODULE: &str = r#"
export function check(locale, options, value) {
    const f = new Intl.NumberFormat(locale, JSON.parse(options));
    const n = Number(value);
    const formatted = f.format(n);
    const parts = f.formatToParts(n);
    if (parts.map(part => part.value).join("") !== formatted) {
        throw Error("parts differ from format");
    }
    return formatted + "\n" + parts.map(part => part.type + ":" + part.value).join("|");
}
"#;

const DECIMAL: &str = "{}";
const PERCENT: &str = r#"{"style":"percent"}"#;
const SHORT: &str = r#"{"notation":"compact"}"#;
const LONG: &str = r#"{"notation":"compact","compactDisplay":"long"}"#;
const USD: &str = r#"{"style":"currency","currency":"USD"}"#;
const USD_STRIP: &str = r#"{"style":"currency","currency":"USD","roundingMode":"floor","trailingZeroDisplay":"stripIfInteger"}"#;
const USD_CODE: &str = r#"{"style":"currency","currency":"USD","currencyDisplay":"code"}"#;
const EUR: &str = r#"{"style":"currency","currency":"EUR"}"#;
const USD_SHORT: &str = r#"{"style":"currency","notation":"compact","currency":"USD"}"#;
const JPY: &str = r#"{"style":"currency","currency":"JPY"}"#;
const NARROW: &str = r#"{"style":"currency","currency":"CAD","currencyDisplay":"narrowSymbol"}"#;
const NARROW_SHORT: &str = r#"{"style":"currency","currency":"CAD","currencyDisplay":"narrowSymbol","notation":"compact"}"#;
const EGP: &str = r#"{"style":"currency","currency":"EGP"}"#;
const FIXED: &str = r#"{"useGrouping":false,"minimumFractionDigits":2,"maximumFractionDigits":2}"#;
const COMPACT_PERCENT: &str = r#"{"style":"percent","notation":"compact"}"#;

#[test]
fn number_format_to_parts_preserves_locale_and_style() {
    let cases = [
        ("en-US", DECIMAL, "1", "1", "integer:1"),
        (
            "en-US",
            DECIMAL,
            "1234.5",
            "1,234.5",
            "integer:1|group:,|integer:234|decimal:.|fraction:5",
        ),
        ("en-US", DECIMAL, "-1.5", "-1.5", "minusSign:-|integer:1|decimal:.|fraction:5"),
        ("en-US", DECIMAL, "-0.05", "-0.05", "minusSign:-|integer:0|decimal:.|fraction:05"),
        ("en-US", DECIMAL, "0", "0", "integer:0"),
        ("en-US", PERCENT, "0.12", "12%", "integer:12|percentSign:%"),
        ("en-US", PERCENT, "-0.125", "-13%", "minusSign:-|integer:13|percentSign:%"),
        (
            "en-US",
            USD,
            "1234.5",
            "$1,234.50",
            "currency:$|integer:1|group:,|integer:234|decimal:.|fraction:50",
        ),
        ("en-US", USD, "-1.5", "-$1.50", "minusSign:-|currency:$|integer:1|decimal:.|fraction:50"),
        (
            "en-US",
            USD_CODE,
            "1",
            "USD\u{a0}1.00",
            "currency:USD|literal:\u{a0}|integer:1|decimal:.|fraction:00",
        ),
        ("en-US", EUR, "1", "€1.00", "currency:€|integer:1|decimal:.|fraction:00"),
        ("en-US", SHORT, "1200", "1.2K", "integer:1|decimal:.|fraction:2|compact:K"),
        ("en-US", SHORT, "1200000", "1.2M", "integer:1|decimal:.|fraction:2|compact:M"),
        (
            "en-US",
            SHORT,
            "-1200000",
            "-1.2M",
            "minusSign:-|integer:1|decimal:.|fraction:2|compact:M",
        ),
        ("en-US", SHORT, "98765", "99K", "integer:99|compact:K"),
        (
            "en-US",
            USD_SHORT,
            "1200000",
            "$1.2M",
            "currency:$|integer:1|decimal:.|fraction:2|compact:M",
        ),
        ("en-US", DECIMAL, "NaN", "NaN", "nan:NaN"),
        ("en-US", DECIMAL, "Infinity", "∞", "infinity:∞"),
        ("en-US", DECIMAL, "-Infinity", "-∞", "minusSign:-|infinity:∞"),
        ("en-US", USD, "NaN", "$NaN", "currency:$|nan:NaN"),
        (
            "de-DE",
            DECIMAL,
            "1234.5",
            "1.234,5",
            "integer:1|group:.|integer:234|decimal:,|fraction:5",
        ),
        (
            "de-DE",
            EUR,
            "1234.5",
            "1.234,50\u{a0}€",
            "integer:1|group:.|integer:234|decimal:,|fraction:50|literal:\u{a0}|currency:€",
        ),
        (
            "de-DE",
            EUR,
            "-1234.5",
            "-1.234,50\u{a0}€",
            "minusSign:-|integer:1|group:.|integer:234|decimal:,|fraction:50|literal:\u{a0}|currency:€",
        ),
        ("de-DE", SHORT, "987654321", "988\u{a0}Mio.", "integer:988|literal:\u{a0}|compact:Mio."),
        ("de-DE", SHORT, "98765", "98.765", "integer:98|group:.|integer:765"),
        ("de-DE", SHORT, "9876", "9876", "integer:9876"),
        ("de-DE", PERCENT, "0.12", "12\u{a0}%", "integer:12|literal:\u{a0}|percentSign:%"),
        ("ja-JP", JPY, "1234", "￥1,234", "currency:￥|integer:1|group:,|integer:234"),
        ("fr-FR", PERCENT, "0.12", "12\u{a0}%", "integer:12|literal:\u{a0}|percentSign:%"),
        (
            "fr-FR",
            EUR,
            "-1234.5",
            "-1\u{202f}234,50\u{a0}€",
            "minusSign:-|integer:1|group:\u{202f}|integer:234|decimal:,|fraction:50|literal:\u{a0}|currency:€",
        ),
        (
            "en-IN",
            DECIMAL,
            "1234567",
            "12,34,567",
            "integer:12|group:,|integer:34|group:,|integer:567",
        ),
        (
            "ar-EG",
            DECIMAL,
            "1234.5",
            "١٬٢٣٤٫٥",
            "integer:١|group:٬|integer:٢٣٤|decimal:٫|fraction:٥",
        ),
        ("zh-CN", SHORT, "1200000", "120万", "integer:120|compact:万"),
        ("en-US", DECIMAL, "-0", "-0", "minusSign:-|integer:0"),
        (
            "en-US",
            r#"{"style":"currency","currency":"USD","roundingMode":"halfEven"}"#,
            "0.825",
            "$0.82",
            "currency:$|integer:0|decimal:.|fraction:82",
        ),
        ("en-US", USD_STRIP, "2.009", "$2", "currency:$|integer:2"),
        (
            "en-US",
            USD_STRIP,
            "2.509",
            "$2.50",
            "currency:$|integer:2|decimal:.|fraction:50",
        ),
        (
            "en-US",
            r#"{"style":"percent","roundingMode":"floor","maximumFractionDigits":1}"#,
            "-0.0141",
            "-1.5%",
            "minusSign:-|integer:1|decimal:.|fraction:5|percentSign:%",
        ),
        (
            "en-US",
            r#"{"notation":"compact","roundingMode":"ceil"}"#,
            "999999.01",
            "1M",
            "integer:1|compact:M",
        ),
        (
            "fr-FR",
            r#"{"notation":"compact","compactDisplay":"long","style":"percent"}"#,
            "10",
            "mille\u{a0}%",
            "compact:mille|literal:\u{a0}|percentSign:%",
        ),
        ("fa-IR", DECIMAL, "-Infinity", "\u{200e}−∞", "literal:\u{200e}|minusSign:−|infinity:∞"),
        ("ar-EG", SHORT, "-Infinity", "\u{61c}-∞", "literal:\u{61c}|minusSign:-|infinity:∞"),
        ("en-US", NARROW, "1", "$1.00", "currency:$|integer:1|decimal:.|fraction:00"),
        ("en-US", FIXED, "1234.5", "1234.50", "integer:1234|decimal:.|fraction:50"),
        (
            "en-US",
            COMPACT_PERCENT,
            "12",
            "1.2K%",
            "integer:1|decimal:.|fraction:2|compact:K|percentSign:%",
        ),
        ("fr-FR", LONG, "1000", "mille", "compact:mille"),
        (
            "es-ES",
            LONG,
            "-1000000000",
            "-1 mil millones",
            "minusSign:-|integer:1|literal: |compact:mil millones",
        ),
        (
            "bn-BD",
            NARROW_SHORT,
            "1200000",
            "১২\u{a0}লা$",
            "integer:১২|literal:\u{a0}|compact:লা|currency:$",
        ),
        (
            "ar-EG",
            EGP,
            "-1234.5",
            "\u{61c}-\u{200f}١٬٢٣٤٫٥٠\u{a0}ج.م.\u{200f}",
            "literal:\u{61c}|minusSign:-|literal:\u{200f}|integer:١|group:٬|integer:٢٣٤|decimal:٫|fraction:٥٠|literal:\u{a0}|currency:ج.م.|literal:\u{200f}",
        ),
        (
            "he-IL",
            USD,
            "-1",
            "\u{200f}\u{200e}-1.00\u{a0}\u{200f}$",
            "literal:\u{200f}\u{200e}|minusSign:-|integer:1|decimal:.|fraction:00|literal:\u{a0}\u{200f}|currency:$",
        ),
        (
            "ar-MA",
            PERCENT,
            "-0.125",
            "\u{200e}-13\u{200e}%\u{200e}",
            "literal:\u{200e}|minusSign:-|integer:13|literal:\u{200e}|percentSign:%|literal:\u{200e}",
        ),
        ("fa-IR", DECIMAL, "-1", "\u{200e}−۱", "literal:\u{200e}|minusSign:−|integer:۱"),
        (
            "zh-CN-u-nu-hanidec",
            DECIMAL,
            "-1234.5",
            "-一,二三四.五",
            "minusSign:-|integer:一|group:,|integer:二三四|decimal:.|fraction:五",
        ),
        (
            "ar-EG",
            USD,
            "-Infinity",
            "\u{61c}-\u{200f}∞\u{a0}US$",
            "literal:\u{61c}|minusSign:-|literal:\u{200f}|infinity:∞|literal:\u{a0}|currency:US$",
        ),
        ("zh-CN-u-nu-hanidec", USD, "-Infinity", "-US$∞", "minusSign:-|currency:US$|infinity:∞"),
    ];
    let mut locales: Vec<_> = cases.iter().map(|case| case.0).collect();
    locales.sort_unstable();
    locales.dedup();
    let blob = pack_base(&PackFilter {
        locales: Some(&locales),
        calendars: Some(&["gregory"]),
    })
    .expect("pack the case locales");
    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("intl pack");
    let module = compile_module("intl_parts.js", MODULE).expect("module compiles");
    for (locale, options, value, formatted, parts) in cases {
        let args = [locale, options, value].map(Value::str);
        let outcome = engine
            .call_stateless(&module, "check", &args, None)
            .unwrap_or_else(|fault| panic!("{locale} {options} {value}: {fault}"));
        let answer = Value::from_bytes(&outcome.value_bytes).expect("decode answer");
        assert_eq!(
            answer.text(),
            format!("{formatted}\n{parts}"),
            "{locale} {options} {value}"
        );
    }
}
