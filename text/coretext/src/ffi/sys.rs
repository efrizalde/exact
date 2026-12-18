//! The public Core Foundation and Core Text declarations this crate calls.
//! `tests/public_api.rs` finds each name in the SDK's headers. Every function
//! here is unsafe to call; the handles of `ffi` are the safe way in.
#![allow(non_upper_case_globals, non_snake_case, clippy::missing_safety_doc)]
use std::ffi::c_void;

pub type CFIndex = isize;
pub type CFTypeRef = *const c_void;
pub type CGFloat = f64;
pub type CGGlyph = u16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CFRange {
    pub location: CFIndex,
    pub length: CFIndex,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: CGFloat,
    pub y: CGFloat,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGSize {
    pub width: CGFloat,
    pub height: CGFloat,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}
pub type CTFontTableTag = u32;
pub type CTFontTableOptions = u32;
pub type CTFontOrientation = u32;
#[repr(C)]
pub struct CTParagraphStyleSetting {
    pub spec: u32,
    pub value_size: usize,
    pub value: *const c_void,
}

pub const kCFNumberSInt8Type: CFIndex = 1;
pub const kCFNumberFloat64Type: CFIndex = 6;
pub const kCFStringEncodingUTF8: u32 = 0x0800_0100;
pub const kCFStringTokenizerUnitLineBreak: usize = 3;
pub const kCTFontUIFontSystem: u32 = 2;
pub const kCTFontUIFontEmphasizedSystem: u32 = 3;
pub const kCTParagraphStyleSpecifierTabStops: u32 = 4;
pub const kCTParagraphStyleSpecifierDefaultTabInterval: u32 = 5;
pub const kCTParagraphStyleSpecifierBaseWritingDirection: u32 = 13;
pub const kCTWritingDirectionLeftToRight: i8 = 0;
pub const kCTWritingDirectionRightToLeft: i8 = 1;
pub const kCTRunStatusRightToLeft: u32 = 1;
pub const kCTFontOrientationDefault: CTFontOrientation = 0;
pub const kCTFontTableOptionNoOptions: CTFontTableOptions = 0;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub static kCFBooleanTrue: CFTypeRef;
    pub static kCFTypeDictionaryKeyCallBacks: c_void;
    pub static kCFTypeDictionaryValueCallBacks: c_void;
    pub static kCFTypeArrayCallBacks: c_void;
    pub static kCFCoreFoundationVersionNumber: f64;
    pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
    pub fn CFStringCreateWithCharacters(
        alloc: CFTypeRef,
        chars: *const u16,
        n: CFIndex,
    ) -> CFTypeRef;
    pub fn CFStringGetLength(string: CFTypeRef) -> CFIndex;
    pub fn CFStringGetCString(string: CFTypeRef, buffer: *mut u8, size: CFIndex, enc: u32) -> u8;
    pub fn CFArrayCreate(
        alloc: CFTypeRef,
        values: *const CFTypeRef,
        n: CFIndex,
        callbacks: *const c_void,
    ) -> CFTypeRef;
    pub fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
    pub fn CFDataGetLength(theData: CFTypeRef) -> CFIndex;
    pub fn CFDataGetBytePtr(theData: CFTypeRef) -> *const u8;
    pub fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, length: CFIndex) -> CFTypeRef;
    pub fn CFBundleGetMainBundle() -> CFTypeRef;
    pub fn CFBundleCopyResourcesDirectoryURL(bundle: CFTypeRef) -> CFTypeRef;
    pub fn CFURLGetFileSystemRepresentation(
        url: CFTypeRef,
        resolveAgainstBase: u8,
        buffer: *mut u8,
        maxBufLen: CFIndex,
    ) -> u8;
    pub fn CFDictionaryCreate(
        alloc: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        n: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    pub fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    pub fn CFNumberCreate(alloc: CFTypeRef, kind: CFIndex, value: *const c_void) -> CFTypeRef;
    pub fn CFLocaleCreate(alloc: CFTypeRef, identifier: CFTypeRef) -> CFTypeRef;
    pub fn CFAttributedStringCreate(
        alloc: CFTypeRef,
        string: CFTypeRef,
        attributes: CFTypeRef,
    ) -> CFTypeRef;
    pub fn CFAttributedStringCreateMutable(alloc: CFTypeRef, max_length: CFIndex) -> CFTypeRef;
    pub fn CFAttributedStringGetLength(string: CFTypeRef) -> CFIndex;
    pub fn CFAttributedStringReplaceString(string: CFTypeRef, range: CFRange, with: CFTypeRef);
    pub fn CFAttributedStringSetAttribute(
        string: CFTypeRef,
        range: CFRange,
        name: CFTypeRef,
        value: CFTypeRef,
    );
    pub fn CFStringTokenizerCreate(
        alloc: CFTypeRef,
        string: CFTypeRef,
        range: CFRange,
        options: usize,
        locale: CFTypeRef,
    ) -> CFTypeRef;
    pub fn CFStringTokenizerSetString(tokenizer: CFTypeRef, string: CFTypeRef, range: CFRange);
    pub fn CFStringTokenizerAdvanceToNextToken(tokenizer: CFTypeRef) -> usize;
    pub fn CFStringTokenizerGetCurrentTokenRange(tokenizer: CFTypeRef) -> CFRange;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    pub static kCTFontTraitsAttribute: CFTypeRef;
    pub static kCTFontWeightTrait: CFTypeRef;
    pub static kCTFontSymbolicTrait: CFTypeRef;
    pub fn CTFontDescriptorCreateWithAttributes(attributes: CFTypeRef) -> CFTypeRef;
    pub static kCTFontAttributeName: CFTypeRef;
    pub static kCTLanguageAttributeName: CFTypeRef;
    pub static kCTParagraphStyleAttributeName: CFTypeRef;
    pub static kCTTypesetterOptionAllowUnboundedLayout: CFTypeRef;
    pub static kCTTypesetterOptionForcedEmbeddingLevel: CFTypeRef;
    pub fn CTFontCreateUIFontForLanguage(
        kind: u32,
        size: CGFloat,
        language: CFTypeRef,
    ) -> CFTypeRef;
    pub fn CTFontCreateWithName(name: CFTypeRef, size: CGFloat, matrix: *const c_void)
        -> CFTypeRef;
    pub fn CTFontCreateWithFontDescriptor(
        descriptor: CFTypeRef,
        size: CGFloat,
        matrix: *const c_void,
    ) -> CFTypeRef;
    pub fn CTFontManagerCreateFontDescriptorFromData(data: CFTypeRef) -> CFTypeRef;
    pub fn CTFontCreateCopyWithAttributes(
        font: CFTypeRef,
        size: CGFloat,
        matrix: *const c_void,
        attributes: CFTypeRef,
    ) -> CFTypeRef;
    pub fn CTFontCopyPostScriptName(font: CFTypeRef) -> CFTypeRef;
    pub fn CTFontGetSize(font: CFTypeRef) -> CGFloat;
    pub fn CTFontGetAscent(font: CFTypeRef) -> CGFloat;
    pub fn CTFontGetDescent(font: CFTypeRef) -> CGFloat;
    pub fn CTFontGetLeading(font: CFTypeRef) -> CGFloat;
    pub fn CTFontGetXHeight(font: CFTypeRef) -> CGFloat;
    pub fn CTFontHasTable(font: CFTypeRef, tag: CTFontTableTag) -> bool;
    pub fn CTFontCopyAvailableTables(font: CFTypeRef, options: CTFontTableOptions) -> CFTypeRef;
    pub fn CTFontCopyTable(
        font: CFTypeRef,
        table: CTFontTableTag,
        options: CTFontTableOptions,
    ) -> CFTypeRef;
    pub fn CTFontGetBoundingRectsForGlyphs(
        font: CFTypeRef,
        orientation: CTFontOrientation,
        glyphs: *const CGGlyph,
        boundingRects: *mut CGRect,
        count: CFIndex,
    ) -> CGRect;
    pub fn CTParagraphStyleCreate(settings: *const CTParagraphStyleSetting, n: usize) -> CFTypeRef;
    pub fn CTTypesetterCreateWithAttributedStringAndOptions(
        string: CFTypeRef,
        options: CFTypeRef,
    ) -> CFTypeRef;
    pub fn CTTypesetterCreateLineWithOffset(
        typesetter: CFTypeRef,
        range: CFRange,
        offset: f64,
    ) -> CFTypeRef;
    pub fn CTTypesetterSuggestLineBreakWithOffset(
        typesetter: CFTypeRef,
        start: CFIndex,
        width: f64,
        offset: f64,
    ) -> CFIndex;
    pub fn CTTypesetterSuggestClusterBreakWithOffset(
        typesetter: CFTypeRef,
        start: CFIndex,
        width: f64,
        offset: f64,
    ) -> CFIndex;
    pub fn CTLineCreateWithAttributedString(string: CFTypeRef) -> CFTypeRef;
    pub fn CTLineGetGlyphRuns(line: CFTypeRef) -> CFTypeRef;
    pub fn CTLineGetTypographicBounds(
        line: CFTypeRef,
        ascent: *mut CGFloat,
        descent: *mut CGFloat,
        leading: *mut CGFloat,
    ) -> f64;
    pub fn CTLineGetTrailingWhitespaceWidth(line: CFTypeRef) -> f64;
    pub fn CTRunGetGlyphCount(run: CFTypeRef) -> CFIndex;
    pub fn CTRunGetAttributes(run: CFTypeRef) -> CFTypeRef;
    pub fn CTRunGetStringRange(run: CFTypeRef) -> CFRange;
    pub fn CTRunGetStatus(run: CFTypeRef) -> u32;
    pub fn CTRunGetTypographicBounds(
        run: CFTypeRef,
        range: CFRange,
        ascent: *mut CGFloat,
        descent: *mut CGFloat,
        leading: *mut CGFloat,
    ) -> f64;
    pub fn CTRunGetGlyphs(run: CFTypeRef, range: CFRange, buffer: *mut CGGlyph);
    pub fn CTRunGetPositions(run: CFTypeRef, range: CFRange, buffer: *mut CGPoint);
    pub fn CTRunGetAdvances(run: CFTypeRef, range: CFRange, buffer: *mut CGSize);
    pub fn CTRunGetStringIndices(run: CFTypeRef, range: CFRange, buffer: *mut CFIndex);
}
