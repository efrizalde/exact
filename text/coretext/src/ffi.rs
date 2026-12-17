//! Core Foundation and Core Text as typed handles (LLP 1186 §5.7). Every
//! foreign call of the crate is made here, behind a function that takes by
//! reference the handles it needs: safe code can hand the frameworks no
//! object that is dead or of another type, and no raw pointer enters or
//! leaves a safe function. `tests/foreign.rs` holds the count of `unsafe`
//! blocks and that each states the fact it relies on.
//!
//! A value of a dropped owner is not passed on:
//!
//! ```compile_fail,E0505
//! use exact_text_coretext::ffi::*;
//! let (key, value) = (CfString::of("key"), CfNumber::i8(1));
//! let entry = (key.object(), value.object());
//! drop(value);
//! CfDictionary::new(&[entry]);
//! ```
//!
//! A string is not a line:
//!
//! ```compile_fail,E0308
//! use exact_text_coretext::ffi::*;
//! let string = CfString::of("not a line");
//! CtLine::runs(&string);
//! ```
//!
//! A run is not kept past its line:
//!
//! ```compile_fail,E0597
//! use exact_text_coretext::ffi::*;
//! let mut string = CfMutableAttributedString::new(&[0x61]);
//! string.set_font(string.all(), &CtFont::system(16.));
//! let typesetter = CtTypesetter::new(&string.freeze(), None);
//! let runs = {
//!     let line = typesetter.line(CFRange::default(), 0.).unwrap();
//!     line.runs()
//! };
//! assert_eq!(runs.len(), 1);
//! ```
//!
//! While the line lives, each of the three compiles:
//!
//! ```
//! use exact_text_coretext::ffi::*;
//! let (key, value) = (CfString::of("key"), CfNumber::i8(1));
//! CfDictionary::new(&[(key.object(), value.object())]);
//! let mut string = CfMutableAttributedString::new(&[0x61]);
//! string.set_font(string.all(), &CtFont::system(16.));
//! let typesetter = CtTypesetter::new(&string.freeze(), None);
//! let line = typesetter.line(CFRange::default(), 0.).unwrap();
//! assert_eq!(CtLine::runs(&line).len(), 1);
//! ```
pub mod sys;
use std::{ffi::c_void, marker::PhantomData, mem::ManuallyDrop, ops::Deref, ptr::NonNull};
use sys::*;
pub use sys::{CFIndex, CFRange, CFTypeRef, CGGlyph, CGPoint, CGRect, CGSize};

/// A live object of any type, borrowed from its owner for `'a`.
#[derive(Clone, Copy)]
pub struct Ref<'a>(NonNull<c_void>, PhantomData<&'a ()>);
impl Ref<'static> {
    /// # Safety
    /// `object` is one of the frameworks' constant objects.
    unsafe fn constant(object: CFTypeRef) -> Self {
        Self(
            NonNull::new(object.cast_mut()).expect("a constant"),
            PhantomData,
        )
    }
}

/// A handle whose object its owner keeps alive for `'a`. It is never
/// released, and the borrow checker ends it with its owner.
pub struct Borrowed<'a, T> {
    handle: ManuallyDrop<T>,
    owner: PhantomData<&'a ()>,
}
impl<T> Deref for Borrowed<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.handle
    }
}

/// One owning handle type for one foreign type.
macro_rules! handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        pub struct $name(NonNull<c_void>);
        impl $name {
            /// Takes a reference the caller owns: a Create or Copy result.
            ///
            /// # Safety
            /// `object` is null or one owned reference to an object of this
            /// type.
            pub unsafe fn own(object: CFTypeRef) -> Option<Self> {
                NonNull::new(object.cast_mut()).map(Self)
            }
            /// A reference the caller borrowed: a Get result.
            ///
            /// # Safety
            /// `object` is null or an object of this type that lives for `'a`.
            pub unsafe fn borrow<'a>(object: CFTypeRef) -> Option<Borrowed<'a, Self>> {
                NonNull::new(object.cast_mut()).map(|object| Borrowed {
                    handle: ManuallyDrop::new(Self(object)),
                    owner: PhantomData,
                })
            }
            /// The object, for a foreign call this module does not make.
            ///
            /// # Safety
            /// The pointer is used only while this handle lives, and only as
            /// an object of this type.
            pub unsafe fn as_ptr(&self) -> CFTypeRef {
                self.0.as_ptr()
            }
            /// The object as a dictionary's key or value.
            pub fn object(&self) -> Ref<'_> {
                Ref(self.0, PhantomData)
            }
        }
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: the handle holds one reference to a live object,
                // and gives it back once.
                unsafe { CFRelease(self.0.as_ptr()) }
            }
        }
    };
}

handle!(
    /// A `CFString`.
    CfString
);
handle!(
    /// A `CFNumber`.
    CfNumber
);
handle!(
    /// A `CFArray`.
    CfArray
);
handle!(
    /// A `CFData`.
    CfData
);
handle!(
    /// A `CFDictionary` whose keys and values it retains.
    CfDictionary
);
handle!(
    /// A `CFLocale`.
    CfLocale
);
handle!(
    /// A `CFStringTokenizer`.
    CfTokenizer
);
handle!(
    /// A `CFMutableAttributedString` whose text and attributes are being set.
    CfMutableAttributedString
);
handle!(
    /// A `CFAttributedString` that nothing changes any longer.
    CfAttributedString
);
handle!(
    /// A `CTFont`.
    CtFont
);
handle!(
    /// A `CTParagraphStyle`.
    CtParagraphStyle
);
handle!(
    /// A `CTTypesetter`.
    CtTypesetterObject
);
handle!(
    /// A `CTLine`.
    CtLine
);
handle!(
    /// A `CTRun`. A line owns its runs, so one is met as a `Borrowed`.
    CtRun
);

impl CfString {
    pub fn new(utf16: &[u16]) -> Self {
        let length = utf16.len() as CFIndex;
        // SAFETY: the characters are read from a live slice of the length
        // passed, and copied.
        unsafe {
            Self::own(CFStringCreateWithCharacters(
                std::ptr::null(),
                utf16.as_ptr(),
                length,
            ))
        }
        .expect("a string")
    }
    pub fn of(text: &str) -> Self {
        Self::new(&text.encode_utf16().collect::<Vec<_>>())
    }
    /// The string's length in UTF-16 units.
    pub fn units(&self) -> CFIndex {
        // SAFETY: the handle is a live string.
        unsafe { CFStringGetLength(self.0.as_ptr()) }
    }
    pub fn text(&self) -> String {
        let mut buffer = vec![0u8; self.units() as usize * 4 + 1];
        let (size, utf8) = (buffer.len() as CFIndex, kCFStringEncodingUTF8);
        // SAFETY: the handle is a live string, and the buffer is as long as
        // the size passed.
        if unsafe { CFStringGetCString(self.0.as_ptr(), buffer.as_mut_ptr(), size, utf8) } == 0 {
            return String::new();
        }
        let end = buffer.iter().position(|&b| b == 0).unwrap_or(0);
        String::from_utf8_lossy(&buffer[..end]).into_owned()
    }
}

impl CfNumber {
    pub fn i8(value: i8) -> Self {
        // SAFETY: the number copies one byte from a live `i8`, the size of
        // the kind passed.
        unsafe {
            Self::own(CFNumberCreate(
                std::ptr::null(),
                kCFNumberSInt8Type,
                (&raw const value).cast(),
            ))
        }
        .expect("a number")
    }
}

impl CfArray {
    fn empty() -> Self {
        // SAFETY: no value is read for a count of zero, and the callbacks
        // are the framework's own for objects.
        unsafe {
            Self::own(CFArrayCreate(
                std::ptr::null(),
                std::ptr::null(),
                0,
                &raw const kCFTypeArrayCallBacks,
            ))
        }
        .expect("an array")
    }
}

impl CfData {
    /// The bytes held by the `CFData`, alive for the handle's lifetime.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the handle is a live `CFData`; `CFDataGetBytePtr` returns a valid pointer
        // to `CFDataGetLength` bytes while the handle lives (or null when length is zero).
        unsafe {
            let len = CFDataGetLength(self.0.as_ptr()).max(0) as usize;
            if len == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(CFDataGetBytePtr(self.0.as_ptr()), len)
            }
        }
    }
}

impl CfDictionary {
    /// A dictionary of live objects, which it retains.
    pub fn new(pairs: &[(Ref<'_>, Ref<'_>)]) -> Self {
        let (mut keys, mut values) = (vec![], vec![]);
        for (key, value) in pairs {
            keys.push(key.0.as_ptr().cast_const());
            values.push(value.0.as_ptr().cast_const());
        }
        // SAFETY: every key and value is an object its `Ref` keeps alive
        // through this call, each array holds the count passed, and the
        // callbacks are the framework's own for objects.
        unsafe {
            Self::own(CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                pairs.len() as CFIndex,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))
        }
        .expect("a dictionary")
    }
    /// A Core Text attributes dictionary holding `font` and optional BCP 47 `lang`.
    pub fn text_attributes(font: &CtFont, lang: Option<&CfString>) -> Self {
        // SAFETY: the framework's attribute-name constants are live for the
        // process, `font` and `lang` are live handles of the types each key
        // takes, and the stack arrays hold `n` entries.
        unsafe {
            let mut keys = [kCTFontAttributeName, std::ptr::null()];
            let mut values = [font.0.as_ptr().cast_const(), std::ptr::null()];
            let mut n: CFIndex = 1;
            if let Some(tag) = lang {
                keys[1] = kCTLanguageAttributeName;
                values[1] = tag.0.as_ptr().cast_const();
                n = 2;
            }
            Self::own(CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                n,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            ))
        }
        .expect("an attributes dictionary")
    }
}

impl CfLocale {
    pub fn new(tag: &CfString) -> Option<Self> {
        // SAFETY: the identifier is a live string.
        unsafe { Self::own(CFLocaleCreate(std::ptr::null(), tag.0.as_ptr())) }
    }
}

impl CfTokenizer {
    /// Creates a reusable word-boundary tokenizer bound to `locale` and initially
    /// attached to `empty`.
    pub fn new(empty: &CfString, locale: Option<&CfLocale>) -> Option<Self> {
        let locale = match locale {
            Some(locale) => locale.0.as_ptr().cast_const(),
            None => std::ptr::null(),
        };
        // SAFETY: `empty` is live, the zero range lies inside it, and `locale`
        // is live or null.
        unsafe {
            Self::own(CFStringTokenizerCreate(
                std::ptr::null(),
                empty.0.as_ptr(),
                CFRange::default(),
                kCFStringTokenizerUnitLineBreak,
                locale,
            ))
        }
    }
    /// Tokenizes `string` into word-boundary ranges, then rebinds the tokenizer
    /// to `empty` so `string` is not retained past this call.
    pub fn words(&mut self, string: &CfString, empty: &CfString) -> Vec<CFRange> {
        let all = CFRange {
            location: 0,
            length: string.units(),
        };
        let mut out = vec![];
        // SAFETY: the tokenizer, `string`, and `empty` are live; `all` spans
        // `string`; resetting to `empty` releases `string` before returning.
        unsafe {
            CFStringTokenizerSetString(self.0.as_ptr(), string.0.as_ptr(), all);
            while CFStringTokenizerAdvanceToNextToken(self.0.as_ptr()) != 0 {
                out.push(CFStringTokenizerGetCurrentTokenRange(self.0.as_ptr()));
            }
            CFStringTokenizerSetString(self.0.as_ptr(), empty.0.as_ptr(), CFRange::default());
        }
        out
    }
}

/// The ranges of the words of `string` as `locale` divides it, in UTF-16
/// units, or `None` when the platform gives no tokenizer.
pub fn words(string: &CfString, locale: Option<&CfLocale>) -> Option<Vec<CFRange>> {
    let all = CFRange {
        location: 0,
        length: string.units(),
    };
    let locale = match locale {
        Some(locale) => locale.0.as_ptr().cast_const(),
        None => std::ptr::null(),
    };
    let unit = kCFStringTokenizerUnitLineBreak;
    // SAFETY: the string is live and the range is the whole of it, the
    // locale is live or null, and the string outlives the tokenizer, which
    // is dropped before this returns.
    let tokenizer = unsafe {
        CfTokenizer::own(CFStringTokenizerCreate(
            std::ptr::null(),
            string.0.as_ptr(),
            all,
            unit,
            locale,
        ))
    }?;
    let mut out = vec![];
    // SAFETY: the tokenizer and the string it reads are live.
    while unsafe { CFStringTokenizerAdvanceToNextToken(tokenizer.0.as_ptr()) } != 0 {
        // SAFETY: the tokenizer is live and stands at a token.
        out.push(unsafe { CFStringTokenizerGetCurrentTokenRange(tokenizer.0.as_ptr()) });
    }
    Some(out)
}

/// The version of Core Foundation the process runs on.
pub fn core_foundation_version() -> f64 {
    // SAFETY: the framework sets its version before any code of the process
    // runs, and nothing writes it.
    unsafe { kCFCoreFoundationVersionNumber }
}

/// An attribute's name, which decides the type of its value.
enum Attribute {
    Font,
    Language,
    ParagraphStyle,
}

impl CfMutableAttributedString {
    /// `utf16` with no attributes.
    pub fn new(utf16: &[u16]) -> Self {
        let text = CfString::new(utf16);
        // SAFETY: a null allocator and no length limit are what the function
        // documents; its result is owned or null.
        let out = unsafe { Self::own(CFAttributedStringCreateMutable(std::ptr::null(), 0)) }
            .expect("an attributed string");
        // SAFETY: both are live and of the types asked, and the empty range
        // lies in the new, empty string.
        unsafe {
            CFAttributedStringReplaceString(out.0.as_ptr(), CFRange::default(), text.0.as_ptr())
        };
        out
    }
    /// The string's length in UTF-16 units.
    pub fn units(&self) -> CFIndex {
        // SAFETY: the handle is a live attributed string.
        unsafe { CFAttributedStringGetLength(self.0.as_ptr()) }
    }
    /// The whole string's range.
    pub fn all(&self) -> CFRange {
        CFRange {
            location: 0,
            length: self.units(),
        }
    }
    pub fn set_font(&mut self, range: CFRange, font: &CtFont) {
        self.set(range, Attribute::Font, font.object())
    }
    /// The language of `range`, as a BCP 47 tag.
    pub fn set_language(&mut self, range: CFRange, tag: &CfString) {
        self.set(range, Attribute::Language, tag.object())
    }
    pub fn set_paragraph_style(&mut self, range: CFRange, style: &CtParagraphStyle) {
        self.set(range, Attribute::ParagraphStyle, style.object())
    }
    /// Only the three setters above call this: each pairs a name with a
    /// value of the type Core Text reads under it.
    fn set(&mut self, range: CFRange, name: Attribute, value: Ref<'_>) {
        let inside = range.location >= 0
            && range.length >= 0
            && range.location.saturating_add(range.length) <= self.units();
        assert!(inside, "an attribute's range lies in its string");
        // SAFETY: the string and the value are live, the range lies in the
        // string, the name is the framework's constant, and the value is of
        // the type that name takes.
        unsafe {
            let name = match name {
                Attribute::Font => kCTFontAttributeName,
                Attribute::Language => kCTLanguageAttributeName,
                Attribute::ParagraphStyle => kCTParagraphStyleAttributeName,
            };
            CFAttributedStringSetAttribute(self.0.as_ptr(), range, name, value.0.as_ptr())
        }
    }
    /// The string as it now is. No handle that could change it remains.
    pub fn freeze(self) -> CfAttributedString {
        CfAttributedString(ManuallyDrop::new(self).0)
    }
}

impl CfAttributedString {
    /// An immutable attributed string carrying `attributes` over all of `string`.
    pub fn new(string: &CfString, attributes: &CfDictionary) -> Self {
        // SAFETY: `string` and `attributes` are live handles of the expected types.
        unsafe {
            Self::own(CFAttributedStringCreate(
                std::ptr::null(),
                string.0.as_ptr(),
                attributes.0.as_ptr(),
            ))
        }
        .expect("an attributed string")
    }
    /// The string's length in UTF-16 units.
    pub fn units(&self) -> CFIndex {
        // SAFETY: the handle is a live attributed string.
        unsafe { CFAttributedStringGetLength(self.0.as_ptr()) }
    }
}

impl CtFont {
    fn ui_font(kind: u32, size: f64) -> Self {
        // SAFETY: the kind is one of Core Text's UI font constants, and a null
        // language asks for the user's own.
        unsafe { Self::own(CTFontCreateUIFontForLanguage(kind, size, std::ptr::null())) }
            .expect("the system font")
    }
    /// The system's regular interface font.
    pub fn system(size: f64) -> Self {
        Self::ui_font(kCTFontUIFontSystem, size)
    }
    /// Apply normalized weight and slant to the system face. Emphasis alone
    /// can mean either semibold or bold, depending on the host.
    pub(crate) fn with_traits(&self, weight: f64, italic: bool) -> Self {
        // SAFETY: the number copies one Float64. The dictionaries retain their
        // typed values under Core Text's constant keys. The descriptor is live
        // through the copy and released once. A zero size preserves the size.
        unsafe {
            let value = CfNumber::own(CFNumberCreate(
                std::ptr::null(),
                kCFNumberFloat64Type,
                (&raw const weight).cast(),
            ))
            .expect("a weight");
            let weight = (Ref::constant(kCTFontWeightTrait), value.object());
            let traits = if italic {
                let slant = CfNumber::i8(1);
                CfDictionary::new(&[
                    weight,
                    (Ref::constant(kCTFontSymbolicTrait), slant.object()),
                ])
            } else {
                CfDictionary::new(&[weight])
            };
            let attrs =
                CfDictionary::new(&[(Ref::constant(kCTFontTraitsAttribute), traits.object())]);
            let desc = CTFontDescriptorCreateWithAttributes(attrs.0.as_ptr());
            assert!(!desc.is_null(), "a font descriptor");
            let font = Self::own(CTFontCreateCopyWithAttributes(
                self.0.as_ptr(),
                0.,
                std::ptr::null(),
                desc,
            ));
            CFRelease(desc);
            font.expect("a styled system font")
        }
    }
    /// The system's emphasized interface font.
    pub fn system_emphasized(size: f64) -> Self {
        Self::ui_font(kCTFontUIFontEmphasizedSystem, size)
    }
    /// The face Core Text answers this PostScript name with, which is
    /// another face when the host has none of that name.
    pub fn named(name: &CfString, size: f64) -> Option<Self> {
        // SAFETY: the name is a live string, and a null matrix is the
        // identity.
        unsafe {
            Self::own(CTFontCreateWithName(
                name.0.as_ptr(),
                size,
                std::ptr::null(),
            ))
        }
    }
    /// Load a `CTFont` directly from raw `.ttf`/`.otf`/`.woff2` font file bytes (`Wave 5a B6`).
    pub fn from_bytes(bytes: &[u8], size: f64) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        // SAFETY: `CFDataCreate` copies `bytes`; descriptor and font are retained/released via `own`.
        unsafe {
            let data = CfData::own(CFDataCreate(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as CFIndex,
            ))?;
            let desc = CTFontManagerCreateFontDescriptorFromData(data.0.as_ptr());
            if desc.is_null() {
                return None;
            }
            let font = Self::own(CTFontCreateWithFontDescriptor(desc, size, std::ptr::null()));
            CFRelease(desc);
            font
        }
    }
    /// Resolve the running Apple app bundle's `Contents/Resources/` (macOS) or bundle root (iOS)
    /// filesystem path so bundled custom font files can be loaded directly by `CoreTextShaper`.
    pub fn main_bundle_resources_dir() -> Option<std::path::PathBuf> {
        // SAFETY: Core Foundation main bundle & URL getters return borrowed/retained handles.
        unsafe {
            let bundle = CFBundleGetMainBundle();
            if bundle.is_null() {
                return None;
            }
            let url = CFBundleCopyResourcesDirectoryURL(bundle);
            if url.is_null() {
                return None;
            }
            let mut buf = [0u8; 4096];
            let ok = CFURLGetFileSystemRepresentation(
                url,
                1,
                buf.as_mut_ptr(),
                (buf.len() - 1) as CFIndex,
            );
            CFRelease(url);
            if ok == 0 {
                return None;
            }
            let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            std::str::from_utf8(&buf[..len])
                .ok()
                .map(std::path::PathBuf::from)
        }
    }
    /// The same face at another size.
    pub fn sized(&self, size: f64) -> Self {
        let null = std::ptr::null();
        // SAFETY: the handle is a live font; a null matrix and null
        // attributes change nothing but the size.
        unsafe {
            Self::own(CTFontCreateCopyWithAttributes(
                self.0.as_ptr(),
                size,
                null,
                null,
            ))
        }
        .expect("a sized copy of a face")
    }
    pub fn postscript_name(&self) -> String {
        // SAFETY: the handle is a live font; the name is an owned string or
        // null.
        unsafe { CfString::own(CTFontCopyPostScriptName(self.0.as_ptr())) }
            .map(|name| name.text())
            .unwrap_or_default()
    }
    pub fn size(&self) -> f64 {
        // SAFETY: the handle is a live font.
        unsafe { CTFontGetSize(self.0.as_ptr()) }
    }
    /// The face's ascent, descent, leading and x-height, in pixels.
    pub fn metrics(&self) -> [f64; 4] {
        let font = self.0.as_ptr();
        // SAFETY: the handle is a live font.
        unsafe {
            [
                CTFontGetAscent(font),
                CTFontGetDescent(font),
                CTFontGetLeading(font),
                CTFontGetXHeight(font),
            ]
        }
    }
    /// Whether the two are the same font to Core Foundation.
    pub fn same(&self, other: &CtFont) -> bool {
        // SAFETY: both handles are live objects.
        unsafe { CFEqual(self.0.as_ptr(), other.0.as_ptr()) != 0 }
    }
    /// The object's address, which is its own while a handle holds it.
    pub fn address(&self) -> usize {
        self.0.as_ptr() as usize
    }
    /// Whether the face contains an OpenType/AAT font table with `tag`.
    pub fn has_table(&self, tag: [u8; 4]) -> bool {
        // SAFETY: the handle is a live font.
        unsafe { CTFontHasTable(self.0.as_ptr(), u32::from_be_bytes(tag)) }
    }
    /// Copies the raw font table bytes for `tag`, if present on the face.
    pub fn table(&self, tag: [u8; 4]) -> Option<CfData> {
        // SAFETY: the handle is a live font; the returned `CFData` is owned or null.
        unsafe {
            CfData::own(CTFontCopyTable(
                self.0.as_ptr(),
                u32::from_be_bytes(tag),
                kCTFontTableOptionNoOptions,
            ))
        }
    }
    /// Returns every 4-byte font table tag exposed by Core Text for this face.
    pub fn table_tags(&self) -> Vec<[u8; 4]> {
        // SAFETY: the handle is a live font; `CTFontCopyAvailableTables` returns an owned
        // `CFArray` of unboxed `CTFontTableTag` values cast to pointers, or null.
        unsafe {
            let Some(array) = CfArray::own(CTFontCopyAvailableTables(
                self.0.as_ptr(),
                kCTFontTableOptionNoOptions,
            )) else {
                return vec![];
            };
            let count = CFArrayGetCount(array.0.as_ptr()).max(0);
            let mut tags = Vec::with_capacity(count as usize);
            for i in 0..count {
                let raw = CFArrayGetValueAtIndex(array.0.as_ptr(), i) as usize as u32;
                tags.push(raw.to_be_bytes());
            }
            tags
        }
    }
    /// Computes the horizontal glyph bounding rectangles for `glyphs`.
    pub fn bounding_rects(&self, glyphs: &[CGGlyph]) -> Vec<CGRect> {
        if glyphs.is_empty() {
            return vec![];
        }
        let mut rects = vec![CGRect::default(); glyphs.len()];
        // SAFETY: the handle is a live font, `glyphs` and `rects` have equal length `glyphs.len()`.
        unsafe {
            CTFontGetBoundingRectsForGlyphs(
                self.0.as_ptr(),
                kCTFontOrientationDefault,
                glyphs.as_ptr(),
                rects.as_mut_ptr(),
                glyphs.len() as CFIndex,
            );
        }
        rects
    }
}
impl Clone for CtFont {
    fn clone(&self) -> Self {
        // SAFETY: the handle is a live object, and the reference retained
        // is the new handle's to release.
        unsafe { Self::own(CFRetain(self.0.as_ptr())) }.expect("a retained font")
    }
}

impl CtParagraphStyle {
    /// A base direction, and tab stops every `interval` pixels with none
    /// authored.
    pub fn new(rtl: bool, interval: f64) -> Self {
        let direction = if rtl {
            kCTWritingDirectionRightToLeft
        } else {
            kCTWritingDirectionLeftToRight
        };
        let none = CfArray::empty();
        let stops: CFTypeRef = none.0.as_ptr();
        let settings = [
            CTParagraphStyleSetting {
                spec: kCTParagraphStyleSpecifierBaseWritingDirection,
                value_size: size_of_val(&direction),
                value: (&raw const direction).cast(),
            },
            CTParagraphStyleSetting {
                spec: kCTParagraphStyleSpecifierTabStops,
                value_size: size_of_val(&stops),
                value: (&raw const stops).cast(),
            },
            CTParagraphStyleSetting {
                spec: kCTParagraphStyleSpecifierDefaultTabInterval,
                value_size: size_of_val(&interval),
                value: (&raw const interval).cast(),
            },
        ];
        // SAFETY: each setting points at a live local of the size it states
        // and of the type its specifier takes, and the style copies or
        // retains each before this returns.
        unsafe { Self::own(CTParagraphStyleCreate(settings.as_ptr(), settings.len())) }
            .expect("a paragraph style")
    }
}

/// A `CTTypesetter` with the length of its string, which bounds every index
/// it is asked about.
pub struct CtTypesetter(CtTypesetterObject, CFIndex);

impl CtTypesetter {
    /// Builds the reusable Core Text typesetter options dictionary for `level`.
    pub fn options(level: Option<u8>) -> CfDictionary {
        let level = level.map(|level| CfNumber::i8(level as i8));
        // SAFETY: the frameworks' constant objects are set before any code
        // of the process runs, and live as long as it does.
        let [unbounded, yes, forced] = unsafe {
            [
                Ref::constant(kCTTypesetterOptionAllowUnboundedLayout),
                Ref::constant(kCFBooleanTrue),
                Ref::constant(kCTTypesetterOptionForcedEmbeddingLevel),
            ]
        };
        let mut options = vec![(unbounded, yes)];
        if let Some(level) = &level {
            options.push((forced, level.object()));
        }
        CfDictionary::new(&options)
    }
    /// The typesetter of `string`, using a prebuilt options dictionary from
    /// [`Self::options`].
    pub fn with_options(string: &CfAttributedString, options: &CfDictionary) -> Self {
        // SAFETY: the string and the options are live, and each option's
        // value is of the type its key documents: a boolean and a number.
        let typesetter = unsafe {
            CtTypesetterObject::own(CTTypesetterCreateWithAttributedStringAndOptions(
                string.0.as_ptr(),
                options.0.as_ptr(),
            ))
        }
        .expect("a typesetter");
        Self(typesetter, string.units())
    }
    /// The typesetter of `string`, with its embedding level forced when one
    /// is given.
    pub fn new(string: &CfAttributedString, level: Option<u8>) -> Self {
        Self::with_options(string, &Self::options(level))
    }
    /// The length of the typesetter's string in UTF-16 units.
    pub fn units(&self) -> CFIndex {
        self.1
    }
    /// The line of `range`, whose tab stops are measured from `offset`
    /// before its start. A range of no length runs to the string's end. A
    /// range outside the string has no line.
    pub fn line(&self, range: CFRange, offset: f64) -> Option<CtLine> {
        let inside = range.location >= 0
            && range.length >= 0
            && range.location.saturating_add(range.length) <= self.1;
        if !inside {
            return None;
        }
        // SAFETY: the handle is a live typesetter and the range lies in its
        // string; the line is owned or null.
        unsafe {
            CtLine::own(CTTypesetterCreateLineWithOffset(
                self.0 .0.as_ptr(),
                range,
                offset,
            ))
        }
    }
    /// How many units from `start` a line `width` wide holds when it breaks
    /// between words; none from a `start` outside the string.
    pub fn suggest_line_break(&self, start: CFIndex, width: f64, offset: f64) -> CFIndex {
        if !(0..self.1).contains(&start) {
            return 0;
        }
        // SAFETY: the handle is a live typesetter and the start lies in its
        // string.
        unsafe { CTTypesetterSuggestLineBreakWithOffset(self.0 .0.as_ptr(), start, width, offset) }
    }
    /// The same, breaking between clusters.
    pub fn suggest_cluster_break(&self, start: CFIndex, width: f64, offset: f64) -> CFIndex {
        if !(0..self.1).contains(&start) {
            return 0;
        }
        // SAFETY: the handle is a live typesetter and the start lies in its
        // string.
        unsafe {
            CTTypesetterSuggestClusterBreakWithOffset(self.0 .0.as_ptr(), start, width, offset)
        }
    }
}

/// One glyph run of a line, in the line's visual order: its values copied
/// out, and its font, which the line keeps alive.
pub struct Run<'a> {
    pub font: Borrowed<'a, CtFont>,
    /// The run's range in the typesetter's string, in UTF-16 units.
    pub range: CFRange,
    /// Whether the run's text is set right to left.
    pub rtl: bool,
    /// The run's typographic width.
    pub width: f64,
    pub glyphs: Vec<CGGlyph>,
    pub positions: Vec<CGPoint>,
    pub advances: Vec<CGSize>,
    /// Each glyph's index in the typesetter's string, in UTF-16 units.
    pub indices: Vec<CFIndex>,
}

impl CtLine {
    /// A single line shaped directly from `string` without building a typesetter.
    pub fn from_attributed(string: &CfAttributedString) -> Self {
        // SAFETY: `string` is a live `CFAttributedString`; the returned `CTLine` is owned.
        unsafe { Self::own(CTLineCreateWithAttributedString(string.0.as_ptr())) }.expect("a line")
    }
    /// The line's typographic width.
    pub fn width(&self) -> f64 {
        let null = std::ptr::null_mut();
        // SAFETY: the handle is a live line, and a null asks for no ascent,
        // descent or leading.
        unsafe { CTLineGetTypographicBounds(self.0.as_ptr(), null, null, null) }
    }
    pub fn trailing_whitespace_width(&self) -> f64 {
        // SAFETY: the handle is a live line.
        unsafe { CTLineGetTrailingWhitespaceWidth(self.0.as_ptr()) }
    }
    /// The line's runs in visual order, each alive while the line is.
    pub fn glyph_runs(&self) -> Vec<Borrowed<'_, CtRun>> {
        // SAFETY: the handle is a live line, which keeps its array of runs
        // while it lives.
        let Some(array) = (unsafe { CfArray::borrow(CTLineGetGlyphRuns(self.0.as_ptr())) }) else {
            return vec![];
        };
        // SAFETY: the array is live.
        let count = unsafe { CFArrayGetCount(array.0.as_ptr()) };
        (0..count)
            .filter_map(|i| {
                // SAFETY: the index is below the array's count, and the
                // array of a line holds runs, which the line keeps.
                unsafe { CtRun::borrow(CFArrayGetValueAtIndex(array.0.as_ptr(), i)) }
            })
            .collect()
    }
    /// The line's runs with their values copied out.
    pub fn runs(&self) -> Vec<Run<'_>> {
        let mut out = vec![];
        for run in self.glyph_runs() {
            let (glyphs, positions, advances, indices) = run.glyphs();
            if let Some(font) = run.font() {
                out.push(Run {
                    font,
                    range: run.range(),
                    rtl: run.rtl(),
                    width: run.width(),
                    glyphs,
                    positions,
                    advances,
                    indices,
                });
            }
        }
        out
    }
}

impl CtRun {
    /// The run's range in the typesetter's string, in UTF-16 units.
    pub fn range(&self) -> CFRange {
        // SAFETY: the handle is a live run.
        unsafe { CTRunGetStringRange(self.0.as_ptr()) }
    }
    /// Whether the run's text is set right to left.
    pub fn rtl(&self) -> bool {
        // SAFETY: the handle is a live run.
        unsafe { CTRunGetStatus(self.0.as_ptr()) & kCTRunStatusRightToLeft != 0 }
    }
    /// The run's typographic width.
    pub fn width(&self) -> f64 {
        let (all, null) = (CFRange::default(), std::ptr::null_mut());
        // SAFETY: the handle is a live run, a range of no length is the
        // whole of it, and a null asks for no ascent, descent or leading.
        unsafe { CTRunGetTypographicBounds(self.0.as_ptr(), all, null, null, null) }
    }
    /// Each glyph, its position on the line, its advance and its index in
    /// the typesetter's string.
    #[allow(clippy::type_complexity)]
    pub fn glyphs(&self) -> (Vec<CGGlyph>, Vec<CGPoint>, Vec<CGSize>, Vec<CFIndex>) {
        let (mut glyphs, mut positions, mut advances, mut indices) =
            (vec![], vec![], vec![], vec![]);
        self.copy_into(&mut glyphs, &mut positions, &mut advances, &mut indices);
        (glyphs, positions, advances, indices)
    }
    /// Copies the run's glyphs, positions, advances, and string indices into
    /// caller-owned reusable buffers.
    pub fn copy_into(
        &self,
        glyphs: &mut Vec<CGGlyph>,
        positions: &mut Vec<CGPoint>,
        advances: &mut Vec<CGSize>,
        indices: &mut Vec<CFIndex>,
    ) {
        let (run, all) = (self.0.as_ptr().cast_const(), CFRange::default());
        // SAFETY: the handle is a live run.
        let n = unsafe { CTRunGetGlyphCount(run) }.max(0) as usize;
        glyphs.clear();
        positions.clear();
        advances.clear();
        indices.clear();
        glyphs.resize(n, 0);
        positions.resize(n, CGPoint::default());
        advances.resize(n, CGSize::default());
        indices.resize(n, 0);
        if n == 0 {
            return;
        }
        // SAFETY: a range of no length asks for every glyph of the run, and
        // each buffer holds the run's glyph count.
        unsafe {
            CTRunGetGlyphs(run, all, glyphs.as_mut_ptr());
            CTRunGetPositions(run, all, positions.as_mut_ptr());
            CTRunGetAdvances(run, all, advances.as_mut_ptr());
            CTRunGetStringIndices(run, all, indices.as_mut_ptr());
        }
    }
}
impl<'a> Borrowed<'a, CtRun> {
    /// The font the run is set in, which the run's line keeps alive.
    pub fn font(&self) -> Option<Borrowed<'a, CtFont>> {
        // SAFETY: the handle is a live run, which keeps its attributes
        // while its line lives.
        let attributes = unsafe { CfDictionary::borrow(CTRunGetAttributes(self.0.as_ptr())) }?;
        // SAFETY: the dictionary is live, and under the font attribute's
        // name a run's attributes hold the font it is set in, or nothing.
        unsafe {
            CtFont::borrow(CFDictionaryGetValue(
                attributes.0.as_ptr(),
                kCTFontAttributeName,
            ))
        }
    }
}

/// A paragraph's UTF-16 text with the byte offset of each unit, and of the end.
/// When `bytes` is empty, the text is pure ASCII and UTF-16 offsets equal byte offsets.
#[derive(Default)]
pub struct Utf16 {
    pub units: Vec<u16>,
    pub bytes: Vec<u32>,
}
impl Utf16 {
    pub fn new(s: &str) -> Self {
        let mut out = Self::default();
        out.fill(s);
        out
    }
    /// Refills reusable buffers with the UTF-16 encoding of `s`.
    pub fn fill(&mut self, s: &str) {
        self.units.clear();
        self.bytes.clear();
        if s.is_ascii() {
            self.units.reserve(s.len());
            self.units.extend(s.bytes().map(u16::from));
            return;
        }
        self.units.reserve(s.len());
        self.bytes.reserve(s.len() + 1);
        for (byte, ch) in s.char_indices() {
            let mut pair = [0; 2];
            for &unit in ch.encode_utf16(&mut pair).iter() {
                self.units.push(unit);
                self.bytes.push(byte as u32);
            }
        }
        self.bytes.push(s.len() as u32);
    }
    /// The byte offset of the scalar holding UTF-16 unit `index`.
    #[inline]
    pub fn byte(&self, index: CFIndex) -> usize {
        let idx = (index.max(0) as usize).min(self.units.len());
        if self.bytes.is_empty() {
            idx
        } else {
            self.bytes[idx] as usize
        }
    }
    /// The UTF-16 offset of the scalar starting at `byte`.
    #[inline]
    pub fn unit(&self, byte: usize) -> CFIndex {
        if self.bytes.is_empty() {
            byte.min(self.units.len()) as CFIndex
        } else {
            self.bytes.partition_point(|&b| (b as usize) < byte) as CFIndex
        }
    }
}
