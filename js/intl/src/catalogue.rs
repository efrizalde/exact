//! Cross-platform ECMA-402 `Intl` catalogue over ONE `icu4x` `BufferProvider`
//! (`icu.postcard`; LLP 1198 D4).
//!
//! Caches resolved formatters by `(locale, options)` so repeated calls with
//! identical keys trigger 0 rebuilds (W10 counted cost law).

use crate::blob::PostcardBlobProvider;
use crate::datetime::{DateComponents, DateParts, DateProvider, DateTimePattern};
use crate::number_parts::{tagged, NumberParts};
use crate::FormatPart;
use chrono::{Datelike, Offset, TimeZone as ChronoTzTrait, Timelike};
use chrono_tz::Tz;
use fixed_decimal::{Decimal, FloatPrecision, Sign, SignedRoundingMode, UnsignedRoundingMode};
use icu_calendar::Date;
use icu_casemap::CaseMapper;
use icu_datetime::fieldsets::enums::CompositeFieldSet;
use icu_datetime::input::{DateTime, Time, ZonedDateTime};
use icu_datetime::{DateTimeFormatter, FormattedDateTime};
use icu_decimal::options::{
    CompactDecimalFormatterOptions, DecimalFormatterOptions, GroupingStrategy,
};
use icu_decimal::{parts, CompactDecimalFormatter, DecimalFormatter};
use icu_experimental::dimension::currency::formatter::CurrencyFormatter;
use icu_experimental::dimension::currency::options::CurrencyFormatterOptions;
use icu_experimental::dimension::currency::CurrencyType;
use icu_experimental::dimension::percent::formatter::PercentFormatterPreferences;
use icu_experimental::dimension::provider::percent::DecimalPercentV1;
use icu_experimental::relativetime::options::Numeric as RtNumeric;
use icu_experimental::relativetime::{RelativeTimeFormatter, RelativeTimeFormatterOptions};
use icu_list::options::{ListFormatterOptions, ListLength};
use icu_list::ListFormatter;
use icu_locale_core::{subtags::Subtag, Locale};
use icu_plurals::{PluralCategory, PluralRules};
use icu_provider::buf::BufferMarker;
use icu_provider::prelude::*;
use icu_time::zone::{iana::IanaParserExtended, IanaParser, UtcOffset};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::hash::Hash;
use std::sync::Arc;
use writeable::adapters::CoreWriteAsPartsWrite;
use writeable::{Part, PartsWrite, Writeable};

/// Per-category upper bound on cached `icu4x` formatters inside [`IntlCatalogue`] so
/// adversarial or high-cardinality locales/options cannot grow host memory without bound
/// across stateless turns (LLP 1184).
pub const MAX_FORMATTER_CACHE_ENTRIES: usize = 64;

struct BoundedCache<K, V> {
    map: HashMap<K, V>,
    order: VecDeque<K>,
    cap: usize,
}

impl<K: Eq + Hash + Clone, V> BoundedCache<K, V> {
    fn new(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    fn insert(&mut self, key: K, val: V) {
        if self.map.contains_key(&key) {
            self.map.insert(key, val);
            return;
        }
        while self.map.len() >= self.cap {
            if let Some(evicted) = self.order.pop_front() {
                self.map.remove(&evicted);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NumberStyle {
    Decimal,
    Percent,
    Currency {
        code: String,
        display: CurrencyDisplay,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberNotation {
    #[default]
    Standard,
    CompactShort,
    CompactLong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurrencyDisplay {
    Symbol,
    NarrowSymbol,
    Code,
}

/// ECMA-402 SetNumberFormatDigitOptions, `roundingMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RoundingMode {
    Ceil,
    Floor,
    Expand,
    Trunc,
    HalfCeil,
    HalfFloor,
    #[default]
    HalfExpand,
    HalfTrunc,
    HalfEven,
}

impl RoundingMode {
    const NAMES: [(&'static str, Self); 9] = [
        ("ceil", Self::Ceil),
        ("floor", Self::Floor),
        ("expand", Self::Expand),
        ("trunc", Self::Trunc),
        ("halfCeil", Self::HalfCeil),
        ("halfFloor", Self::HalfFloor),
        ("halfExpand", Self::HalfExpand),
        ("halfTrunc", Self::HalfTrunc),
        ("halfEven", Self::HalfEven),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::NAMES
            .into_iter()
            .find_map(|(s, mode)| (s == name).then_some(mode))
    }

    pub fn name(self) -> &'static str {
        Self::NAMES
            .into_iter()
            .find_map(|(s, mode)| (mode == self).then_some(s))
            .expect("every rounding mode has an ECMA-402 name")
    }

    fn signed(self) -> SignedRoundingMode {
        match self {
            Self::Ceil => SignedRoundingMode::Ceil,
            Self::Floor => SignedRoundingMode::Floor,
            Self::Expand => SignedRoundingMode::Unsigned(UnsignedRoundingMode::Expand),
            Self::Trunc => SignedRoundingMode::Unsigned(UnsignedRoundingMode::Trunc),
            Self::HalfCeil => SignedRoundingMode::HalfCeil,
            Self::HalfFloor => SignedRoundingMode::HalfFloor,
            Self::HalfExpand => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfExpand),
            Self::HalfTrunc => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfTrunc),
            Self::HalfEven => SignedRoundingMode::Unsigned(UnsignedRoundingMode::HalfEven),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrailingZeroDisplay {
    #[default]
    Auto,
    StripIfInteger,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NumberOptions {
    pub style: NumberStyle,
    pub notation: NumberNotation,
    pub use_grouping: bool,
    pub min_fraction_digits: Option<u8>,
    pub max_fraction_digits: Option<u8>,
    pub rounding_mode: RoundingMode,
    pub trailing_zero_display: TrailingZeroDisplay,
}

impl Default for NumberOptions {
    fn default() -> Self {
        Self {
            style: NumberStyle::Decimal,
            notation: NumberNotation::Standard,
            use_grouping: true,
            min_fraction_digits: None,
            max_fraction_digits: None,
            rounding_mode: RoundingMode::default(),
            trailing_zero_display: TrailingZeroDisplay::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleLength {
    Full,
    Long,
    Medium,
    Short,
}

impl StyleLength {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Long => "long",
            Self::Medium => "medium",
            Self::Short => "short",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DateTimeOptions {
    pub date_style: Option<StyleLength>,
    pub time_style: Option<StyleLength>,
    pub time_zone: Option<String>,
    pub components: DateComponents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluralKind {
    Cardinal,
    Ordinal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKind {
    Conjunction,
    Disjunction,
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListWidth {
    Long,
    Short,
    Narrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelativeUnit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelativeWidth {
    Long,
    Short,
    Narrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelativeNumeric {
    Always,
    Auto,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DateKey {
    locale: String,
    date_style: Option<StyleLength>,
    time_style: Option<StyleLength>,
    has_tz: bool,
    components: DateComponents,
}

struct CachedDateTimeFmt {
    formatter: DateTimeFormatter<CompositeFieldSet>,
    pattern: Arc<DateTimePattern>,
}

struct CachedNumberFmt {
    digits: NumberDigits,
    affixes: NumberAffixes,
    numbering_system: Subtag,
}

// ICU4X exposes the resolved numbering system on the successful DecimalDigitsV1 request.
// Observe that request during construction so locale fallback needs no second lookup.
struct FormatterData<'a> {
    provider: &'a PostcardBlobProvider,
    numbering_system: Cell<Option<Subtag>>,
}

impl DynamicDataProvider<BufferMarker> for FormatterData<'_> {
    fn load_data(
        &self,
        marker: DataMarkerInfo,
        req: DataRequest,
    ) -> Result<DataResponse<BufferMarker>, DataError> {
        let response = self.provider.load_data(marker, req)?;
        if marker.id == icu_decimal::provider::DecimalDigitsV1::INFO.id {
            self.numbering_system
                .set(req.id.marker_attributes.as_str().parse().ok());
        }
        Ok(response)
    }
}

pub struct ResolvedNumberOptions {
    pub locale: String,
    pub numbering_system: Subtag,
    pub options: NumberOptions,
}

enum NumberDigits {
    Standard(DecimalFormatter),
    Compact(CompactDecimalFormatter),
}

enum NumberAffixes {
    Decimal,
    Percent(DataPayload<DecimalPercentV1>),
    Currency {
        positive: NumberPattern,
        negative: NumberPattern,
    },
}

/// One unchanged cross-platform ECMA-402 catalogue reading a `.postcard` blob.
pub struct IntlCatalogue {
    provider: PostcardBlobProvider,
    iana: IanaParserExtended<IanaParser>,
    casemap: CaseMapper,
    numbers: BoundedCache<(String, NumberOptions), CachedNumberFmt>,
    datetimes: BoundedCache<DateKey, CachedDateTimeFmt>,
    plurals: BoundedCache<(String, PluralKind), PluralRules>,
    lists: BoundedCache<(String, ListKind, ListWidth), ListFormatter>,
    relatives:
        BoundedCache<(String, RelativeUnit, RelativeWidth, RelativeNumeric), RelativeTimeFormatter>,
    formatter_builds: u64,
}

impl IntlCatalogue {
    /// Initialize from an immutable `icu.postcard` asset (all-locales or `app.json`-pruned).
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, String> {
        let provider = PostcardBlobProvider::from_bytes(bytes)?;
        let iana = IanaParserExtended::try_new_with_buffer_provider(&provider)
            .map_err(|e| format!("load IanaParser from icu.postcard: {e}"))?;
        let casemap = CaseMapper::try_new_with_buffer_provider(&provider)
            .map_err(|e| format!("load CaseMapper from icu.postcard: {e}"))?;
        Ok(Self {
            provider,
            iana,
            casemap,
            numbers: BoundedCache::new(MAX_FORMATTER_CACHE_ENTRIES),
            datetimes: BoundedCache::new(MAX_FORMATTER_CACHE_ENTRIES),
            plurals: BoundedCache::new(MAX_FORMATTER_CACHE_ENTRIES),
            lists: BoundedCache::new(MAX_FORMATTER_CACHE_ENTRIES),
            relatives: BoundedCache::new(MAX_FORMATTER_CACHE_ENTRIES),
            formatter_builds: 0,
        })
    }

    /// Counted W10 metric: total formatter constructions performed on cache misses.
    pub fn formatter_builds(&self) -> u64 {
        self.formatter_builds
    }

    /// Current cached formatter counts across `(numbers, datetimes, plurals, lists, relatives)`.
    pub fn cache_len(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.numbers.len(),
            self.datetimes.len(),
            self.plurals.len(),
            self.lists.len(),
            self.relatives.len(),
        )
    }

    /// Underlying `BufferProvider` for inspection or companion crates.
    pub fn provider(&self) -> &PostcardBlobProvider {
        &self.provider
    }

    /// Validate `locale_tag` and `options` and warm the cached number formatter.
    pub fn validate_number_options(
        &mut self,
        locale_tag: &str,
        options: &NumberOptions,
    ) -> Result<(), String> {
        self.ensure_number_formatter(locale_tag, options)?;
        Ok(())
    }

    /// Combine the cached formatter's locale and currency data with this instance's precision.
    /// An absent maximum selects compact notation's combined precision rule.
    pub fn resolve_number_options(
        &mut self,
        locale_tag: &str,
        mut options: NumberOptions,
    ) -> Result<ResolvedNumberOptions, String> {
        let key = self.ensure_number_formatter(locale_tag, &options)?;
        let fmt = self.numbers.get(&key).expect("just inserted");
        let numbering_system = fmt.numbering_system;
        let (mut locale, canonical) = key;
        if let Some((base, extension)) = locale.split_once("-u-") {
            if extension.strip_prefix("nu-") != Some(numbering_system.as_str()) {
                locale.truncate(base.len());
            }
        }
        options.style = canonical.style;
        let (min, max) = resolved_fraction_digits(&options, fmt.currency_digits());
        if max.is_some() {
            options.min_fraction_digits = Some(min);
            options.max_fraction_digits = max;
        }
        Ok(ResolvedNumberOptions {
            locale,
            numbering_system,
            options,
        })
    }

    /// Validate `locale_tag` and `DateTimeOptions` (including IANA `timeZone`) eagerly and warm
    /// the cached `DateTimeFormatter`.
    pub fn validate_datetime_options(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
    ) -> Result<(), String> {
        self.resolve_datetime_options(locale_tag, options).map(drop)
    }

    /// Validate `locale_tag` and `PluralKind` eagerly and warm the cached `PluralRules`.
    pub fn validate_plural_options(
        &mut self,
        locale_tag: &str,
        kind: PluralKind,
    ) -> Result<(), String> {
        self.ensure_plural_rules(locale_tag, kind)?;
        Ok(())
    }

    /// Validate `locale_tag` and list options eagerly and warm the cached `ListFormatter`.
    pub fn validate_list_options(
        &mut self,
        locale_tag: &str,
        kind: ListKind,
        width: ListWidth,
    ) -> Result<(), String> {
        self.ensure_list_formatter(locale_tag, kind, width)?;
        Ok(())
    }

    /// Validate `locale_tag` eagerly (canonical BCP 47 tag).
    pub fn validate_locale(&self, locale_tag: &str) -> Result<(), String> {
        let _ = parse_locale(locale_tag)?;
        Ok(())
    }

    pub fn format_number(
        &mut self,
        locale_tag: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<String, String> {
        let mut text = CoreWriteAsPartsWrite(String::new());
        self.write_number(locale_tag, options, value, &mut text)?;
        Ok(text.0)
    }

    /// Joining the ECMA-402 parts reproduces [`Self::format_number`] for the same arguments.
    pub fn format_number_parts(
        &mut self,
        locale_tag: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<Vec<FormatPart>, String> {
        let mut out = NumberParts::new(&options.style);
        self.write_number(locale_tag, options, value, &mut out)?;
        Ok(out.parts)
    }

    fn write_number(
        &mut self,
        locale_tag: &str,
        options: &NumberOptions,
        value: f64,
        sink: &mut impl PartsWrite,
    ) -> Result<(), String> {
        let key = self.ensure_number_formatter(locale_tag, options)?;
        self.numbers
            .get(&key)
            .expect("just inserted")
            .write(value, options, sink)
    }

    fn ensure_number_formatter(
        &mut self,
        locale_tag: &str,
        options: &NumberOptions,
    ) -> Result<(String, NumberOptions), String> {
        let (canonical_locale, locale) = canonicalize_locale_for_cache(locale_tag, false)?;
        let canonical_opts = canonicalize_number_options(options);
        let key = (canonical_locale, canonical_opts);
        if !self.numbers.contains_key(&key) {
            let built = self.build_number_formatter(&locale, &key.1)?;
            self.numbers.insert(key.clone(), built);
            self.formatter_builds += 1;
        }
        Ok(key)
    }

    fn build_number_formatter(
        &self,
        locale: &Locale,
        options: &NumberOptions,
    ) -> Result<CachedNumberFmt, String> {
        let mut dec_opts = DecimalFormatterOptions::default();
        dec_opts.grouping_strategy = Some(if options.use_grouping {
            GroupingStrategy::Auto
        } else {
            GroupingStrategy::Never
        });
        let mut compact_opts = CompactDecimalFormatterOptions::default();
        if !options.use_grouping {
            compact_opts.grouping_strategy = Some(GroupingStrategy::Never);
        }
        let data = FormatterData {
            provider: &self.provider,
            numbering_system: Cell::new(None),
        };
        let digits = match options.notation {
            NumberNotation::Standard => {
                let f =
                    DecimalFormatter::try_new_with_buffer_provider(&data, locale.into(), dec_opts)
                        .map_err(|e| format!("DecimalFormatter({locale}): {e}"))?;
                NumberDigits::Standard(f)
            }
            NumberNotation::CompactShort => {
                let f = CompactDecimalFormatter::try_new_short_with_buffer_provider(
                    &data,
                    locale.into(),
                    compact_opts,
                )
                .map_err(|e| format!("CompactDecimalFormatter short({locale}): {e}"))?;
                NumberDigits::Compact(f)
            }
            NumberNotation::CompactLong => {
                let f = CompactDecimalFormatter::try_new_long_with_buffer_provider(
                    &data,
                    locale.into(),
                    compact_opts,
                )
                .map_err(|e| format!("CompactDecimalFormatter long({locale}): {e}"))?;
                NumberDigits::Compact(f)
            }
        };
        let affixes = match &options.style {
            NumberStyle::Decimal => NumberAffixes::Decimal,
            NumberStyle::Percent => {
                let prefs: PercentFormatterPreferences = locale.into();
                let data_locale = DecimalPercentV1::make_locale(prefs.locale_preferences);
                let essential = DataProvider::<DecimalPercentV1>::load(
                    &self.provider.as_deserializing(),
                    DataRequest {
                        id: DataIdentifierBorrowed::for_locale(&data_locale),
                        ..Default::default()
                    },
                )
                .map_err(|e| format!("DecimalPercentV1({locale}): {e}"))?
                .payload;
                NumberAffixes::Percent(essential)
            }
            NumberStyle::Currency { code, display } => {
                let ctype = CurrencyType::try_from_str(code)
                    .map_err(|e| format!("invalid ISO currency code `{code}`: {e}"))?;
                let opts = CurrencyFormatterOptions::default();
                let fmt = match display {
                    CurrencyDisplay::Symbol => {
                        CurrencyFormatter::try_new_symbol_with_buffer_provider(
                            &self.provider,
                            locale.into(),
                            ctype,
                            opts,
                        )
                    }
                    CurrencyDisplay::NarrowSymbol => {
                        CurrencyFormatter::try_new_symbol_narrow_with_buffer_provider(
                            &self.provider,
                            locale.into(),
                            ctype,
                            opts,
                        )
                    }
                    CurrencyDisplay::Code => CurrencyFormatter::try_new_code_with_buffer_provider(
                        &self.provider,
                        locale.into(),
                        ctype,
                        opts,
                    ),
                }
                .map_err(|e| format!("CurrencyFormatter({locale}, {code}): {e}"))?;
                // CurrencyFormatter enforces the minor unit. Keep its affixes and default
                // precision so it cannot round the caller's digits a second time.
                NumberAffixes::Currency {
                    positive: NumberPattern::currency(&fmt, 1)?,
                    negative: NumberPattern::currency(&fmt, -1)?,
                }
            }
        };
        let numbering_system = data
            .numbering_system
            .get()
            .ok_or("missing decimal numbering system")?;
        Ok(CachedNumberFmt {
            digits,
            affixes,
            numbering_system,
        })
    }

    fn ensure_datetime_formatter(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
    ) -> Result<&CachedDateTimeFmt, String> {
        let (canonical_locale, locale) = canonicalize_locale_for_cache(locale_tag, true)?;
        let has_tz = options.time_zone.is_some() && options.time_style.is_some();
        let key = DateKey {
            locale: canonical_locale,
            date_style: options.date_style,
            time_style: options.time_style,
            components: options.components,
            has_tz,
        };
        if !self.datetimes.contains_key(&key) {
            let source = FormatterData {
                provider: &self.provider,
                numbering_system: Cell::new(None),
            };
            let data = DateProvider {
                data: source.as_deserializing(),
                components: options.components,
            };
            let formatter =
                DateTimeFormatter::try_new_unstable(&data, (&locale).into(), options.fieldset()?)
                    .map_err(|e| format!("DateTimeFormatter({locale_tag}): {e}"))?;
            // Name-only patterns never request digits. Use the same locale fallback
            // as NumberFormat and reuse its cached formatter in that case.
            let numbering_system = match source.numbering_system.get() {
                Some(digits) => digits,
                None => {
                    let number_key =
                        self.ensure_number_formatter(locale_tag, &NumberOptions::default())?;
                    self.numbers
                        .get(&number_key)
                        .expect("just inserted")
                        .numbering_system
                }
            };
            let pattern = Arc::new(DateTimePattern::new(
                &formatter,
                locale,
                options,
                numbering_system,
            )?);
            self.datetimes
                .insert(key.clone(), CachedDateTimeFmt { formatter, pattern });
            self.formatter_builds += 1;
        }
        Ok(self.datetimes.get(&key).expect("just inserted"))
    }

    fn time_zone(&self, options: &DateTimeOptions) -> Result<(Tz, icu_time::TimeZone), String> {
        let name = options.time_zone.as_deref().unwrap_or("UTC");
        let zone = self.iana.as_borrowed().parse(name);
        let canonical = match zone.canonical {
            "Etc/UTC" | "Etc/GMT" => "UTC",
            "Etc/Unknown" => name,
            id => id,
        };
        let tz = canonical
            .parse()
            .map_err(|_| format!("unknown IANA timeZone `{name}`"))?;
        Ok((tz, zone.time_zone))
    }

    /// Return the cached date pattern and the canonical time zone for this instance.
    pub fn resolve_datetime_options(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
    ) -> Result<(Arc<DateTimePattern>, &'static str), String> {
        let (tz, _) = self.time_zone(options)?;
        let cached = self.ensure_datetime_formatter(locale_tag, options)?;
        Ok((cached.pattern.clone(), tz.name()))
    }

    pub fn format_datetime(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<String, String> {
        Ok(self
            .formatted_datetime(locale_tag, options, epoch_ms)?
            .write_to_string()
            .into_owned())
    }

    pub fn format_datetime_parts(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<Vec<FormatPart>, String> {
        let mut out = DateParts::default();
        self.formatted_datetime(locale_tag, options, epoch_ms)?
            .write_to_parts(&mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.0)
    }

    fn formatted_datetime(
        &mut self,
        locale_tag: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<FormattedDateTime<'_>, String> {
        let (tz, bcp47_tz) = self.time_zone(options)?;
        let secs = epoch_ms.div_euclid(1000);
        let nanos = (epoch_ms.rem_euclid(1000) as u32) * 1_000_000;
        let utc_dt = chrono::DateTime::from_timestamp(secs, nanos)
            .ok_or_else(|| format!("timestamp out of range: {epoch_ms}"))?;
        let local = tz.from_utc_datetime(&utc_dt.naive_utc());
        let offset_secs = local.offset().fix().local_minus_utc();

        let iso_date = Date::try_new_iso(local.year(), local.month() as u8, local.day() as u8)
            .map_err(|e| format!("invalid calendar date: {e}"))?;
        let icu_time = Time::try_new(
            local.hour() as u8,
            local.minute() as u8,
            local.second() as u8,
            0,
        )
        .map_err(|e| format!("invalid time: {e}"))?;

        let dtf = &self
            .ensure_datetime_formatter(locale_tag, options)?
            .formatter;
        let utc_off = UtcOffset::try_from_seconds(offset_secs)
            .map_err(|e| format!("invalid UTC offset {offset_secs}: {e}"))?;
        let zone_info = bcp47_tz.with_offset(Some(utc_off)).at_date_time(DateTime {
            date: iso_date,
            time: icu_time,
        });
        let zdt = ZonedDateTime {
            date: iso_date.to_any(),
            time: icu_time,
            zone: zone_info,
        };
        Ok(dtf.format(&zdt))
    }

    fn ensure_plural_rules(
        &mut self,
        locale_tag: &str,
        kind: PluralKind,
    ) -> Result<(String, PluralKind), String> {
        let (canonical_locale, locale) = canonicalize_locale_for_cache(locale_tag, false)?;
        let key = (canonical_locale, kind);
        if !self.plurals.contains_key(&key) {
            let rules = match kind {
                PluralKind::Cardinal => PluralRules::try_new_cardinal_with_buffer_provider(
                    &self.provider,
                    (&locale).into(),
                ),
                PluralKind::Ordinal => PluralRules::try_new_ordinal_with_buffer_provider(
                    &self.provider,
                    (&locale).into(),
                ),
            }
            .map_err(|e| format!("PluralRules({locale_tag}): {e}"))?;
            self.plurals.insert(key.clone(), rules);
            self.formatter_builds += 1;
        }
        Ok(key)
    }

    pub fn select_plural(
        &mut self,
        locale_tag: &str,
        kind: PluralKind,
        value: f64,
    ) -> Result<&'static str, String> {
        let key = self.ensure_plural_rules(locale_tag, kind)?;
        // ECMA-402 §16.5.2 ResolvePlural: non-finite values (NaN, ±Infinity) always return "other".
        if !value.is_finite() {
            return Ok("other");
        }
        let rules = self.plurals.get(&key).expect("just inserted");
        let dec = f64_to_decimal(value)?;
        let cat = rules.category_for(&dec);
        Ok(match cat {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        })
    }

    fn ensure_list_formatter(
        &mut self,
        locale_tag: &str,
        kind: ListKind,
        width: ListWidth,
    ) -> Result<(String, ListKind, ListWidth), String> {
        let (canonical_locale, locale) = canonicalize_locale_for_cache(locale_tag, false)?;
        let key = (canonical_locale, kind, width);
        if !self.lists.contains_key(&key) {
            let opts = ListFormatterOptions::default().with_length(match width {
                ListWidth::Long => ListLength::Wide,
                ListWidth::Short => ListLength::Short,
                ListWidth::Narrow => ListLength::Narrow,
            });
            let lf = match kind {
                ListKind::Conjunction => ListFormatter::try_new_and_with_buffer_provider(
                    &self.provider,
                    (&locale).into(),
                    opts,
                ),
                ListKind::Disjunction => ListFormatter::try_new_or_with_buffer_provider(
                    &self.provider,
                    (&locale).into(),
                    opts,
                ),
                ListKind::Unit => ListFormatter::try_new_unit_with_buffer_provider(
                    &self.provider,
                    (&locale).into(),
                    opts,
                ),
            }
            .map_err(|e| format!("ListFormatter({locale_tag}): {e}"))?;
            self.lists.insert(key.clone(), lf);
            self.formatter_builds += 1;
        }
        Ok(key)
    }

    pub fn format_list(
        &mut self,
        locale_tag: &str,
        kind: ListKind,
        width: ListWidth,
        items: &[&str],
    ) -> Result<String, String> {
        let key = self.ensure_list_formatter(locale_tag, kind, width)?;
        let lf = self.lists.get(&key).expect("just inserted");
        Ok(lf
            .format(items.iter().copied())
            .write_to_string()
            .into_owned())
    }

    pub fn format_relative_time(
        &mut self,
        locale_tag: &str,
        unit: RelativeUnit,
        width: RelativeWidth,
        numeric: RelativeNumeric,
        value: f64,
    ) -> Result<String, String> {
        let (canonical_locale, locale) = canonicalize_locale_for_cache(locale_tag, false)?;
        let key = (canonical_locale, unit, width, numeric);
        if !self.relatives.contains_key(&key) {
            let mut opts = RelativeTimeFormatterOptions::default();
            opts.numeric = match numeric {
                RelativeNumeric::Always => Some(RtNumeric::Always),
                RelativeNumeric::Auto => Some(RtNumeric::Auto),
            };
            let rtf = build_relative_formatter(&self.provider, &locale, unit, width, opts)?;
            self.relatives.insert(key.clone(), rtf);
            self.formatter_builds += 1;
        }
        let rtf = self.relatives.get(&key).expect("just inserted");
        let dec = f64_to_decimal(value)?;
        Ok(rtf.format(dec).write_to_string().into_owned())
    }

    pub fn to_locale_upper_case(&self, locale_tag: &str, text: &str) -> Result<String, String> {
        let locale = parse_locale(locale_tag)?;
        Ok(self
            .casemap
            .as_borrowed()
            .uppercase_to_string(text, &locale.id)
            .into_owned())
    }

    pub fn to_locale_lower_case(&self, locale_tag: &str, text: &str) -> Result<String, String> {
        let locale = parse_locale(locale_tag)?;
        Ok(self
            .casemap
            .as_borrowed()
            .lowercase_to_string(text, &locale.id)
            .into_owned())
    }
}

fn parse_locale(tag: &str) -> Result<Locale, String> {
    tag.parse::<Locale>()
        .map_err(|e| format!("invalid BCP 47 locale `{tag}`: {e}"))
}

/// Canonicalize a BCP 47 tag for cache keying: normalizes subtag casing and drops private-use
/// (`-x-...`), transformed (`-t-...`), and other non-formatting extensions so distinct
/// `-x-1`, `-x-2`, ... tags collapse to one cache entry. Keeps Unicode extensions (`-u-...`)
/// when relevant (`keep_unicode = true`, e.g. `-u-ca-` for `DateTimeFormat`, or `-u-nu-` for
/// number formatting).
fn canonicalize_locale_for_cache(
    tag: &str,
    keep_all_unicode: bool,
) -> Result<(String, Locale), String> {
    let mut locale = parse_locale(tag)?;
    locale.extensions.private.clear();
    locale.extensions.transform.clear();
    locale.extensions.other.clear();
    if !keep_all_unicode {
        let nu_key = icu_locale_core::extensions::unicode::key!("nu");
        let nu = locale.extensions.unicode.keywords.get(&nu_key).cloned();
        locale.extensions.unicode.clear();
        if let Some(val) = nu {
            locale.extensions.unicode.keywords.set(nu_key, val);
        }
    }
    let key = locale.write_to_string().into_owned();
    Ok((key, locale))
}

fn canonicalize_number_options(options: &NumberOptions) -> NumberOptions {
    let style = match &options.style {
        NumberStyle::Currency { code, display } => NumberStyle::Currency {
            code: code.to_ascii_uppercase(),
            display: *display,
        },
        other => other.clone(),
    };
    // Symbol and code currency formats use the short compact scale.
    let notation = match (&style, options.notation) {
        (NumberStyle::Currency { .. }, NumberNotation::CompactLong) => NumberNotation::CompactShort,
        _ => options.notation,
    };
    NumberOptions {
        style,
        notation,
        use_grouping: options.use_grouping,
        // Precision, rounding and padding apply per value and share a formatter.
        ..Default::default()
    }
}

impl CachedNumberFmt {
    fn currency_digits(&self) -> Option<u8> {
        match &self.affixes {
            NumberAffixes::Currency { positive, .. } => Some(positive.fraction_digits),
            _ => None,
        }
    }

    fn write(
        &self,
        value: f64,
        options: &NumberOptions,
        sink: &mut impl PartsWrite,
    ) -> Result<(), String> {
        let negative = !value.is_nan() && value.is_sign_negative();
        if !value.is_finite() {
            let token = if value.is_nan() {
                tagged("nan", "NaN")
            } else {
                tagged("infinity", "∞")
            };
            if negative && matches!(self.affixes, NumberAffixes::Decimal) {
                // Decimal signs belong to the digit formatter. Signed zero supplies
                // the localized sign and direction marks without a compact label.
                let zero = Decimal::from(0).with_sign(Sign::Negative);
                let pattern = match &self.digits {
                    NumberDigits::Standard(f) => NumberPattern::capture(f.format(&zero))?,
                    NumberDigits::Compact(f) => NumberPattern::capture(
                        f.format_with_exponent(&zero, 0)
                            .map_err(|e| e.to_string())?,
                    )?,
                };
                return sink
                    .with_part(parts::MINUS_SIGN, |w| pattern.write(&token, w))
                    .map_err(|e| e.to_string());
            }
            return self
                .affixes
                .write(token, negative, sink)
                .map_err(|e| e.to_string());
        }
        let compact = match &self.digits {
            NumberDigits::Standard(_) => None,
            NumberDigits::Compact(f) => Some(f),
        };
        let (mut dec, exponent) = rounded_decimal(value, options, compact, self.currency_digits())?;
        if !matches!(self.affixes, NumberAffixes::Decimal) {
            dec.set_sign(Sign::None);
        }
        match &self.digits {
            NumberDigits::Standard(f) => self.affixes.write(f.format(&dec), negative, sink),
            NumberDigits::Compact(f) => {
                let formatted = f
                    .format_with_exponent(&dec, exponent)
                    .map_err(|e| e.to_string())?;
                self.affixes
                    .write(tagged("compact", formatted), negative, sink)
            }
        }
        .map_err(|e| e.to_string())
    }
}

impl NumberAffixes {
    fn write(
        &self,
        number: impl Writeable,
        negative: bool,
        sink: &mut impl PartsWrite,
    ) -> fmt::Result {
        match self {
            Self::Decimal => number.write_to_parts(sink),
            Self::Percent(payload) => {
                let ess = payload.get();
                if negative {
                    ess.signed_pattern
                        .interpolate((number, tagged("minusSign", &ess.minus_sign)))
                        .write_to_parts(sink)
                } else {
                    ess.unsigned_pattern
                        .interpolate([number])
                        .write_to_parts(sink)
                }
            }
            Self::Currency {
                positive,
                negative: minus,
            } => {
                let pattern = if negative { minus } else { positive };
                pattern.write(number, sink)
            }
        }
    }
}

// ICU marks the amount independently of the locale's digits and separators.
#[derive(Default)]
struct NumberPattern {
    text: String,
    number: std::ops::Range<usize>,
    fraction_digits: u8,
}

impl NumberPattern {
    fn write(&self, number: impl Writeable, sink: &mut (impl PartsWrite + ?Sized)) -> fmt::Result {
        sink.write_str(&self.text[..self.number.start])?;
        number.write_to_parts(sink)?;
        sink.write_str(&self.text[self.number.end..])
    }

    fn capture(formatted: impl Writeable) -> Result<Self, String> {
        let mut pattern = Self::default();
        formatted
            .write_to_parts(&mut pattern)
            .map_err(|e| e.to_string())?;
        Ok(pattern)
    }

    fn currency(fmt: &CurrencyFormatter<DecimalFormatter>, sample: i32) -> Result<Self, String> {
        let pattern = Self::capture(fmt.format_fixed_decimal(&Decimal::from(sample)))?;
        if pattern.number.is_empty() {
            return Err("currency pattern lacks an amount".into());
        }
        Ok(pattern)
    }
}

impl fmt::Write for NumberPattern {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.text.push_str(s);
        Ok(())
    }
}

impl PartsWrite for NumberPattern {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let start = self.text.len();
        write(self)?;
        if part == parts::INTEGER {
            self.number = start..self.text.len();
        } else if part == parts::FRACTION {
            self.number.end = self.text.len();
            self.fraction_digits = self.text[start..].chars().count() as u8;
        }
        Ok(())
    }
}

fn resolved_fraction_digits(
    options: &NumberOptions,
    currency_digits: Option<u8>,
) -> (u8, Option<u8>) {
    let min = options.min_fraction_digits;
    let max = options.max_fraction_digits;
    if options.notation != NumberNotation::Standard && min.is_none() && max.is_none() {
        return (0, None);
    }
    let (default_min, default_max) = match (options.notation, currency_digits) {
        (NumberNotation::Standard, Some(digits)) => (digits, digits),
        _ if options.style == NumberStyle::Percent => (0, 0),
        _ => (0, 3),
    };
    let max = max.unwrap_or(default_max.max(min.unwrap_or(0)));
    (min.unwrap_or(default_min.min(max)), Some(max))
}

fn f64_to_decimal(value: f64) -> Result<Decimal, String> {
    Decimal::try_from_f64(value, FloatPrecision::RoundTrip)
        .map_err(|e| format!("invalid decimal {value}: {e}"))
}

fn rounded_decimal(
    value: f64,
    options: &NumberOptions,
    compact: Option<&CompactDecimalFormatter>,
    currency_digits: Option<u8>,
) -> Result<(Decimal, u8), String> {
    let mut dec = f64_to_decimal(value)?;
    if options.style == NumberStyle::Percent {
        // Shift in decimal to avoid binary multiplication error. Drop the shifted leading zero.
        dec.multiply_pow10(2);
        dec.trim_start();
    }
    let (min, max) = resolved_fraction_digits(options, currency_digits);
    let magnitude = dec.nonzero_magnitude_start();
    let mut exponent = compact.map_or(0, |f| f.compact_exponent_for_magnitude(magnitude));
    // Compact defaults keep the more precise of two significant digits and a whole significand.
    let position = match max {
        Some(max) => i16::from(exponent) - i16::from(max),
        None => i16::from(exponent).min(magnitude - 1),
    };
    dec.round_with_mode(position, options.rounding_mode.signed());
    if let Some(f) = compact {
        // A carry can change the compact pattern, for example 999.9 to 1K.
        let rounded_magnitude = dec.nonzero_magnitude_start();
        if rounded_magnitude != magnitude {
            exponent = f.compact_exponent_for_magnitude(rounded_magnitude);
        }
        dec.multiply_pow10(-i16::from(exponent));
    }
    dec.trim_end();
    if let Some(f) = compact {
        // Some locales spell out one unit, such as French “mille”. Padding can
        // select a different plural pattern even though there are no digits to pad.
        if min > 0 && exponent > 0 && dec == Decimal::from(1) {
            let one = f
                .format_with_exponent(&dec, exponent)
                .map_err(|e| e.to_string())?;
            if NumberPattern::capture(one)?.number.is_empty() {
                return Ok((dec, exponent));
            }
        }
    }
    dec.pad_end(-i16::from(min));
    if options.trailing_zero_display == TrailingZeroDisplay::StripIfInteger {
        // ECMA-402 tests the rounded significand, including any change in compact exponent.
        dec.trim_end_if_integer();
    }
    Ok((dec, exponent))
}

fn build_relative_formatter(
    provider: &PostcardBlobProvider,
    locale: &Locale,
    unit: RelativeUnit,
    width: RelativeWidth,
    opts: RelativeTimeFormatterOptions,
) -> Result<RelativeTimeFormatter, String> {
    let prefs = locale.into();
    let res = match (unit, width) {
        (RelativeUnit::Second, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_second_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Second, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_second_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Second, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_second_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Minute, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_minute_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Minute, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_minute_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Minute, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_minute_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Hour, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_hour_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Hour, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_hour_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Hour, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_hour_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Day, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_day_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Day, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_day_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Day, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_day_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Week, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_week_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Week, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_week_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Week, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_week_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Month, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_month_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Month, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_month_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Month, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_month_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Quarter, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_quarter_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Quarter, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_quarter_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Quarter, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_quarter_with_buffer_provider(
                provider, prefs, opts,
            )
        }
        (RelativeUnit::Year, RelativeWidth::Long) => {
            RelativeTimeFormatter::try_new_long_year_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Year, RelativeWidth::Short) => {
            RelativeTimeFormatter::try_new_short_year_with_buffer_provider(provider, prefs, opts)
        }
        (RelativeUnit::Year, RelativeWidth::Narrow) => {
            RelativeTimeFormatter::try_new_narrow_year_with_buffer_provider(provider, prefs, opts)
        }
    };
    res.map_err(|e| format!("RelativeTimeFormatter({locale}): {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_scaling_avoids_binary_float_artifacts_and_applies_before_rounding() {
        let mut options = NumberOptions {
            style: NumberStyle::Percent,
            ..Default::default()
        };
        for (value, min, max, expected) in [
            (0.5, None, None, "50"),
            (0.14, None, Some(20), "14"),
            (-0.1234, None, None, "-12"),
            (0.005, None, None, "1"),
            (-0.1234, None, Some(2), "-12.34"),
            (-0.1234, None, Some(1), "-12.3"),
            (0.005, None, Some(1), "0.5"),
            (0.5, Some(2), Some(2), "50.00"),
            (0.12001, None, Some(2), "12"),
            (12.0, None, None, "1200"),
        ] {
            options.min_fraction_digits = min;
            options.max_fraction_digits = max;
            let (dec, _) = rounded_decimal(value, &options, None, None).unwrap();
            assert_eq!(dec.to_string(), expected);
        }
    }

    #[test]
    fn rounding_mode_selects_how_ties_and_non_ties_round() {
        // Non-ties distinguish directed modes, and both even and odd ties distinguish halfEven.
        let table = [
            ("ceil", ["2", "-1", "2", "-1", "3"]),
            ("floor", ["1", "-2", "1", "-2", "2"]),
            ("expand", ["2", "-2", "2", "-2", "3"]),
            ("trunc", ["1", "-1", "1", "-1", "2"]),
            ("halfCeil", ["1", "-1", "2", "-1", "3"]),
            ("halfFloor", ["1", "-1", "1", "-2", "2"]),
            ("halfExpand", ["1", "-1", "2", "-2", "3"]),
            ("halfTrunc", ["1", "-1", "1", "-1", "2"]),
            ("halfEven", ["1", "-1", "2", "-2", "2"]),
        ];
        for (name, want) in table {
            let options = NumberOptions {
                max_fraction_digits: Some(0),
                rounding_mode: RoundingMode::from_name(name).unwrap(),
                ..Default::default()
            };
            for (value, want) in [1.1, -1.1, 1.5, -1.5, 2.5].into_iter().zip(want) {
                let (dec, _) = rounded_decimal(value, &options, None, None).unwrap();
                assert_eq!(dec.to_string(), want, "{name} of {value}");
            }
        }
        assert!(RoundingMode::from_name("bogus").is_none());
    }

    #[test]
    fn resolved_fraction_digits_defaults_standard_percent_max_from_min() {
        let std_default = NumberOptions {
            style: NumberStyle::Percent,
            ..Default::default()
        };
        assert_eq!(resolved_fraction_digits(&std_default, None), (0, Some(0)));

        let std_min2 = NumberOptions {
            style: NumberStyle::Percent,
            min_fraction_digits: Some(2),
            ..Default::default()
        };
        assert_eq!(resolved_fraction_digits(&std_min2, None), (2, Some(2)));

        let std_max1 = NumberOptions {
            style: NumberStyle::Percent,
            max_fraction_digits: Some(1),
            ..Default::default()
        };
        assert_eq!(resolved_fraction_digits(&std_max1, None), (0, Some(1)));

        let compact_percent = NumberOptions {
            style: NumberStyle::Percent,
            notation: NumberNotation::CompactShort,
            ..Default::default()
        };
        assert_eq!(resolved_fraction_digits(&compact_percent, None), (0, None));
    }

    #[test]
    fn number_options_keeps_style_and_notation_independent() {
        let compact_usd = NumberOptions {
            style: NumberStyle::Currency {
                code: "USD".into(),
                display: CurrencyDisplay::Symbol,
            },
            notation: NumberNotation::CompactShort,
            ..Default::default()
        };
        let compact_percent = NumberOptions {
            style: NumberStyle::Percent,
            notation: NumberNotation::CompactShort,
            ..Default::default()
        };
        let std_percent = NumberOptions {
            style: NumberStyle::Percent,
            notation: NumberNotation::Standard,
            ..Default::default()
        };
        assert_ne!(compact_usd, compact_percent);
        assert_ne!(compact_percent, std_percent);
    }
}
