//! Single cross-platform `icu4x` `BufferProvider` ECMA-402 catalogue for exact3
//! (LLP 1198 D4).
//!
//! Runtime code never links `compiled_data` or `icu_*_data`; it reads an immutable
//! `.postcard` blob (`icu.postcard`, defaulting to all world locales + `-u-ca-`
//! calendars + IANA time zones, or automatically pruned when `app.json` declares
//! `locales`). `Intl.Collator` lives in the separate opt-in `exact-js-intl-collator`
//! crate reading `icu-collator.postcard` (P9).
#![forbid(unsafe_code)]

pub mod blob;
pub mod catalogue;
mod datetime;
mod number_parts;

pub use blob::{BlobBuilder, PostcardBlobProvider};
pub use catalogue::{
    CurrencyDisplay, DateTimeOptions, IntlCatalogue, ListKind, ListWidth, NumberNotation,
    NumberOptions, NumberStyle, PluralKind, RelativeNumeric, RelativeUnit, RelativeWidth,
    RoundingMode, StyleLength, TrailingZeroDisplay, MAX_FORMATTER_CACHE_ENTRIES,
};
pub use datetime::{DateComponents, DateTimePattern};

/// A localized field or literal in ECMA-402 output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatPart {
    pub part_type: &'static str,
    pub value: String,
}

pub use FormatPart as NumberFormatPart;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_invalid_postcard_blob_is_refused() {
        assert!(PostcardBlobProvider::from_bytes(b"NOT_ICU").is_err());
        let empty = BlobBuilder::new().finish().expect("encode empty blob");
        let p = PostcardBlobProvider::from_bytes(&empty).expect("decode empty blob");
        assert_eq!(p.marker_count(), 0);
        assert_eq!(p.unique_payload_count(), 0);
    }
}
