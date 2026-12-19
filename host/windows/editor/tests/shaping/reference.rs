//! Collect the layout's native draws without asking the trial to segment text.
use super::run::Glyph;
use exact_windows_editor::Decoration;
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    slice,
};
use windows::Win32::{
    Foundation::{E_INVALIDARG, E_UNEXPECTED},
    Graphics::DirectWrite::*,
};
use windows_core::{implement, w, ComObject, IUnknown, OutRef, Ref, Result, BOOL};

pub struct Reference {
    pub analyzer: IDWriteTextAnalyzer,
    pub face: IDWriteFontFace,
    pub script: DWRITE_SCRIPT_ANALYSIS,
    pub rtl: bool,
    pub glyphs: Vec<Glyph>,
    pub map: Vec<usize>,
    pub starts: Vec<usize>,
    pub lines: Vec<usize>,
}

#[derive(Debug, PartialEq)]
struct Draw {
    x: f32,
    size: f32,
    level: u32,
    baseline: f32,
    start: usize,
    face: IDWriteFontFace,
    glyphs: Vec<Glyph>,
    map: Vec<u16>,
}

#[implement(
    IDWriteTextRenderer,
    IDWriteTextAnalysisSource,
    IDWriteTextAnalysisSink
)]
struct Capture {
    text: Vec<u16>,
    draws: RefCell<Vec<Draw>>,
    script: Cell<Option<DWRITE_SCRIPT_ANALYSIS>>,
}

fn capture(text: &[u16]) -> ComObject<Capture> {
    ComObject::new(Capture {
        text: text.to_vec(),
        draws: RefCell::default(),
        script: Cell::default(),
    })
}

pub fn layout(text: &[u16]) -> Result<Reference> {
    render(text, None)
}

pub fn render(text: &[u16], width: Option<f32>) -> Result<Reference> {
    let capture = capture(text);
    let analyzer = unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let format = factory.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16.,
            w!(""),
        )?;
        if width.is_some() {
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 22., 17.)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        } else {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        }
        let layout =
            factory.CreateTextLayout(text, &format, width.unwrap_or(4_000_000.), f32::MAX)?;
        layout.Draw(None, &capture.to_interface::<IDWriteTextRenderer>(), 0., 0.)?;
        let analyzer = factory.CreateTextAnalyzer()?;
        analyzer.AnalyzeScript(
            &capture.to_interface::<IDWriteTextAnalysisSource>(),
            0,
            text.len() as u32,
            &capture.to_interface::<IDWriteTextAnalysisSink>(),
        )?;
        analyzer
    };
    let mut draws = capture.draws.take();
    draws.sort_unstable_by_key(|d| d.start);
    let first = draws.first().ok_or(E_UNEXPECTED)?;
    let mut lines = vec![0];
    for pair in draws.windows(2) {
        if pair[0].baseline != pair[1].baseline {
            lines.push(pair[1].start);
        }
    }
    let mut result = Reference {
        lines,
        analyzer,
        face: first.face.clone(),
        script: capture.script.get().ok_or(E_UNEXPECTED)?,
        rtl: first.level % 2 == 1,
        glyphs: Vec::new(),
        map: Vec::new(),
        starts: draws.iter().map(|r| r.start).collect(),
    };
    for draw in draws {
        assert_eq!(draw.size, 16.);
        assert_eq!(draw.start, result.map.len());
        assert_eq!(draw.level % 2 == 1, result.rtl);
        assert_eq!(draw.face, result.face);
        let base = result.glyphs.len();
        result
            .map
            .extend(draw.map.into_iter().map(|v| base + v as usize));
        result.glyphs.extend(draw.glyphs);
    }
    assert_eq!(result.map.len(), text.len());
    Ok(result)
}

impl IDWritePixelSnapping_Impl for Capture_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(true.into())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.)
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        unsafe {
            *transform = DWRITE_MATRIX {
                m11: 1.,
                m22: 1.,
                ..Default::default()
            }
        };
        Ok(())
    }
}

impl IDWriteTextRenderer_Impl for Capture_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        baseline: f32,
        mode: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        description: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            let r = run.as_ref().ok_or(E_INVALIDARG)?;
            let d = description.as_ref().ok_or(E_INVALIDARG)?;
            if mode != DWRITE_MEASURING_MODE_NATURAL
                || r.isSideways.as_bool()
                || d.clusterMap.is_null()
                || r.glyphIndices.is_null()
                || r.glyphAdvances.is_null()
            {
                return Err(E_UNEXPECTED.into());
            }
            let glyphs = (0..r.glyphCount as usize)
                .map(|i| Glyph {
                    id: *r.glyphIndices.add(i),
                    advance: *r.glyphAdvances.add(i),
                    offset: if r.glyphOffsets.is_null() {
                        Default::default()
                    } else {
                        *r.glyphOffsets.add(i)
                    },
                })
                .collect();
            let draw = Draw {
                x,
                size: r.fontEmSize,
                level: r.bidiLevel,
                baseline,
                start: d.textPosition as usize,
                face: r.fontFace.as_ref().ok_or(E_UNEXPECTED)?.clone(),
                glyphs,
                map: slice::from_raw_parts(d.clusterMap, d.stringLength as usize).to_vec(),
            };
            self.draws
                .try_borrow_mut()
                .map_err(|_| E_UNEXPECTED)?
                .push(draw);
        }
        Ok(())
    }
    fn DrawUnderline(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_UNDERLINE,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: *const DWRITE_STRIKETHROUGH,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
}

impl IDWriteTextAnalysisSource_Impl for Capture_Impl {
    fn GetTextAtPosition(&self, pos: u32, data: *mut *mut u16, len: *mut u32) -> Result<()> {
        let tail = self.text.get(pos as usize..).unwrap_or_default();
        unsafe {
            *data = if tail.is_empty() {
                std::ptr::null_mut()
            } else {
                tail.as_ptr().cast_mut()
            };
            *len = tail.len() as u32;
        }
        Ok(())
    }
    fn GetTextBeforePosition(&self, pos: u32, data: *mut *mut u16, len: *mut u32) -> Result<()> {
        unsafe {
            *data = if pos == 0 {
                std::ptr::null_mut()
            } else {
                self.text.as_ptr().cast_mut()
            };
            *len = pos.min(self.text.len() as u32);
        }
        Ok(())
    }
    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }
    fn GetLocaleName(&self, pos: u32, len: *mut u32, name: *mut *mut u16) -> Result<()> {
        unsafe {
            *name = w!("").0.cast_mut();
            *len = (self.text.len() as u32).saturating_sub(pos);
        }
        Ok(())
    }
    fn GetNumberSubstitution(
        &self,
        pos: u32,
        len: *mut u32,
        sub: OutRef<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        unsafe { *len = (self.text.len() as u32).saturating_sub(pos) };
        sub.write(None)
    }
}

impl IDWriteTextAnalysisSink_Impl for Capture_Impl {
    fn SetScriptAnalysis(
        &self,
        _: u32,
        _: u32,
        analysis: *const DWRITE_SCRIPT_ANALYSIS,
    ) -> Result<()> {
        let current = unsafe { analysis.as_ref().copied() }.ok_or(E_INVALIDARG)?;
        if self
            .script
            .replace(Some(current))
            .is_some_and(|s| s != current)
        {
            return Err(E_INVALIDARG.into());
        }
        Ok(())
    }
    fn SetLineBreakpoints(&self, _: u32, _: u32, _: *const DWRITE_LINE_BREAKPOINT) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn SetBidiLevel(&self, _: u32, _: u32, _: u8, _: u8) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
    fn SetNumberSubstitution(
        &self,
        _: u32,
        _: u32,
        _: Ref<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        Err(E_UNEXPECTED.into())
    }
}

#[test]
fn seeded_partial_font_queries_match_full_system_fallback(
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use windows_core::Interface;
    unsafe {
        let factory: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fallback = factory.GetSystemFontFallback()?;
        let collection: IDWriteFontCollection = factory
            .GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)?
            .cast()?;
        for sample in [
            "東京への訪問。".repeat(128),
            "abc العربية 東 🦊 क्‍ष א ב 한글".repeat(12),
            "東".to_owned() + &"a".repeat(31) + "👩‍🚀" + &"b".repeat(256),
            "x".repeat(70) + "\u{10ffff}a",
        ] {
            let mut previous = None;
            let mut changed = sample.clone();
            changed.insert(sample.floor_char_boundary(sample.len() / 2), 'X');
            for (text, weight) in [
                (&sample, DWRITE_FONT_WEIGHT_NORMAL),
                (&changed, DWRITE_FONT_WEIGHT_NORMAL),
                (&sample, DWRITE_FONT_WEIGHT_NORMAL),
                (&sample, DWRITE_FONT_WEIGHT_BOLD),
            ] {
                let data: Vec<u16> = text.encode_utf16().collect();
                let units = data.len() as u32;
                let full = capture(&data).to_interface::<IDWriteTextAnalysisSource>();
                let query = |text: &[u16], at, count| {
                    let local;
                    let source = if text.len() == data.len() {
                        &full
                    } else {
                        local = capture(text).to_interface::<IDWriteTextAnalysisSource>();
                        &local
                    };
                    let mut length = 0;
                    let mut font = None;
                    let mut scale = 1.;
                    fallback
                        .MapCharacters(
                            source,
                            at,
                            count,
                            &collection,
                            w!("Segoe UI"),
                            weight,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            &mut length,
                            &mut font,
                            &mut scale,
                        )
                        .map_err(|e| e.to_string())?;
                    Ok((length, (font, scale)))
                };
                let mut at = 0;
                for (range, (face, scale)) in
                    super::spans::adjacent_fonts(&mut previous, weight, &data, query)?
                {
                    let (n, (full, size)) = query(&data, at, units - at)?;
                    assert_eq!(range, at..at + n);
                    assert_eq!(scale, size);
                    match (face, full) {
                        (Some(a), Some(b)) => {
                            let left: IDWriteFontFace5 = a.CreateFontFace()?.cast()?;
                            let right = b.CreateFontFace()?;
                            assert!(left.Equals(&right).as_bool(), "different fonts at {at}");
                        }
                        (None, None) => (),
                        _ => panic!("missing font at {at}"),
                    }
                    at += n;
                }
                assert_eq!(at, units);
            }
        }
    }
    Ok(())
}

use local as fallback;

fn field_format(factory: &IDWriteFactory) -> Result<IDWriteTextFormat> {
    unsafe {
        factory.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16.,
            w!(""),
        )
    }
}

#[path = "suffix.rs"]
mod suffix;

#[path = "worker.rs"]
mod worker;

mod local {
    include!("../../src/tsf/fallback.rs");

    use windows_core::w;

    #[test]
    fn seeded_local_fallback_keeps_native_layout() -> Result<()> {
        let text: Vec<_> = "東京の電車と駅 ភាសាខ្មែរ אב 12 🦊 "
            .repeat(32)
            .encode_utf16()
            .collect();
        assert!(frequent(&text));
        assert!(!frequent(&text[..511]));
        assert!(!frequent(&[0xAC00; 2048]));
        assert!(!frequent(
            &"ដើម្បីបំពេញការងារកម្មវិធីកុំព្យូទ័រ "
                .repeat(64)
                .encode_utf16()
                .collect::<Vec<_>>()
        ));
        assert!(!frequent(&[0x3042; 2048]));
        compare_layout(&text)
    }

    #[test]
    fn seeded_reuse_needs_repeated_labels_among_latin_words() -> Result<()> {
        for phrase in [
            "A 東京駅 B 新宿駅 C 品川駅 ",
            "GPU 렌더링 CPU 테스트 16 ms ",
            "नाम Name पता Address शहर City ईमेल Email ",
            "নাম Name ঠিকানা Address শহর City ফোন Phone ",
            "பெயர் Name முகவரி Address நகரம் City ",
            "A ภูเก็ต B กรุงเทพ C เชียงใหม่ ",
            "A ບ້ານ B ເມືອງ C ສະບາຍດີ ",
            "A နေ B အချိန် C နာမည် D ရန်ကုန် ",
        ] {
            let units: Vec<_> = phrase.repeat(48).encode_utf16().collect();
            assert!(frequent(&units), "{phrase}");
            assert!(!frequent(&units[..511]));
            compare_layout(&units)?;
        }
        for text in [
            "第1区 第2区 第3区 第4区 ".repeat(80),
            "한국어 입력 테스트 ".repeat(80),
            "फ़ोन 1234 खाता नाम पता मोबाइल 555 100 ".repeat(80),
            "ไทย 1 คน 2 เรา 3 ".repeat(80),
            (0..128)
                .map(|n| {
                    format!(
                        "Bus {}{} ",
                        char::from_u32(0x915 + n / 16).unwrap(),
                        char::from_u32(0x915 + n % 16).unwrap()
                    )
                })
                .collect(),
            "Latin עברית كتب ".repeat(80),
            format!("A {}", "京".repeat(17)).repeat(80),
            (0..256)
                .map(|n| format!("Stop {n} 北{} ", char::from_u32(0x4e00 + n).unwrap()))
                .collect(),
        ] {
            assert!(!frequent(&text.encode_utf16().collect::<Vec<_>>()));
        }
        Ok(())
    }

    #[test]
    fn seeded_repeated_labels_can_follow_other_scripts_or_tabs() -> Result<()> {
        for phrase in [
            "Αθήνα 東京 Ελλάδα 新宿 Αθήνα 品川 ",
            "Москва 서울 центр 한국어 данные 주소 ",
            "محطة 東京 مدينة 新宿 عاصمة 品川 ",
            "नाम Адрес पता Город शहर Имя ",
            "สถานี 東京 เมือง 新宿 จังหวัด 品川 ",
            "東京역 서울駅 南京駅 경로道 北駅 ",
            "東京\t新宿\t品川\t北区\t",
        ] {
            let mut text: Vec<_> = phrase.repeat(64).encode_utf16().collect();
            assert!(
                Table::for_text(&text, None).is_some_and(|t| t.reuse),
                "{phrase}"
            );
            assert!(!frequent(&text[..511]));
            compare_layout(&text)?;
            text.splice(32..32, "X🦊".encode_utf16());
            compare_layout(&text)?;
        }
        for draft in [
            "東京 上海 大阪 南京 京都 北京 ".repeat(64),
            "한국어 입력 테스트 서울 구로 ".repeat(64),
            "東京🐱 広島🐼 札幌🐽 ".repeat(64),
            "1. 東京 2. 新宿 3. 品川 4. 北区 ".repeat(64),
            "东京 ✓ 新宿 ✗ 広島 ✓ ".repeat(64),
            (0..256)
                .map(|n| format!("Москва 北{} ", char::from_u32(0x4e00 + n).unwrap()))
                .collect(),
        ] {
            assert!(!frequent(&draft.encode_utf16().collect::<Vec<_>>()));
        }
        Ok(())
    }

    #[test]
    fn seeded_repeated_labels_use_whole_font_requests_across_scripts() -> Result<()> {
        for phrase in [
            "1\u{200b}東京 2\u{200b}新宿 3\u{200b}品川 ",
            "1\u{2028}東京 2\u{2029}新宿 ",
            "Name 𠀀𠀁 City 𠀂𠀃 ",
            "Stop 金老 Place 樂金 ",
            "Station ﾄｳｷｮｳ City ｼﾝｼﾞｭｸ ",
            "Label ﾡﾢﾣ Code ﾤﾥﾦ ",
            "Label ㄅㄆㄇㄈ Help ㄚㄛㄜ ",
            "Name ⠝⠁⠍⠑ Code ⠉⠕⠙⠑ ",
            "ከተማ City መንገድ Street ስም Name ",
            "City ᐃᖃᓗᐃᑦ Name ᓄᓇᕗᑦ ",
            "Name ᏣᎳᎩ Home ᎣᏏᏲ ",
            "Name ꆈꌠꉙ City ꆈꌠ ",
            "Name ꕙꔤ City ꕢꕎ ",
            "City ܫܠܡܐ ",
            "שלום ދިވެހި ",
            "Name ࠀࠁࠂࠃ ",
            "City ߞߊ߲ ",
            "City ࡌࡀࡍࡃࡀ ",
            "ܫܠܡܐ مرحبا ",
            "ދިވެހި عربي ",
        ] {
            let mut text: Vec<_> = phrase.repeat(64).encode_utf16().collect();
            assert!(frequent(&text), "{phrase}");
            assert!(!frequent(&text[..511]));
            compare_layout(&text)?;
            let middle = text.len() / 2;
            text.splice(middle..middle, "X🦊".encode_utf16());
            compare_layout(&text)?;
        }
        for text in [
            "1\u{a0}東京 2\u{202f}新宿 3　品川 4-北区 ".repeat(64),
            "🔴 Red 🟢 Green 🟡 Yellow ".repeat(64),
            "1 𠀀𠀁 2 𠀂𠀃 ".repeat(64),
            "ܫܠܡܐ ١٢ ܫܠܡܐ 34 ".repeat(64),
            "1 ދިވެހި 2 ދިވެހި ".repeat(64),
            "City \u{0750} ".repeat(96),
            (0..256)
                .map(|i| format!("A {} ", char::from_u32(0x20000 + i).unwrap()))
                .collect(),
            (0..128)
                .map(|i| format!("1\u{200b}北{} ", char::from_u32(0x4e00 + i).unwrap()))
                .collect(),
        ] {
            assert!(!frequent(&text.encode_utf16().collect::<Vec<_>>()));
        }
        Ok(())
    }

    #[test]
    fn seeded_worker_eligibility_is_independent_of_reuse() {
        let unique = (0..256)
            .map(|n| format!("Bus {n} 北{} ", char::from_u32(0x4e00 + n).unwrap()))
            .collect::<String>();
        let units = unique.encode_utf16().collect::<Vec<_>>();
        assert!(!frequent(&units));
        assert!(!dense_fallback(units.len(), units.iter().copied()));
        let defer = |text: &[u16]| defer_layout(text.len(), text.iter().copied());
        assert!(!defer(&units[..1023]));
        assert!(defer(&units[..1024]));
        // The threshold counts UTF-16 units across runs. A supplementary
        // letter contributes two. The intervening Latin text contributes none.
        for letter in [
            'ߞ', 'ࡌ', 'ස', 'བ', 'ᜀ', 'ᠮ', 'ᤁ', 'ᥐ', 'ᨠ', 'ᬓ', 'ⵜ', 'ꠍ', 'ꤰ', 'ꦏ', 'ꪀ', 'ꯀ', '𐕰',
            '𐺀', '𑀅', '𑊀', '𓀀', '𖄀', '𖹀', '𖼀', '𘬀', '𛰀', '𞊐', '𞤀',
        ] {
            let count = 256 / letter.len_utf16();
            let mut text = letter.to_string().repeat(count - 1);
            assert!(!defer(&text.encode_utf16().collect::<Vec<_>>()));
            text.push(letter);
            assert!(defer(&text.encode_utf16().collect::<Vec<_>>()), "{letter}");
            let mut mixed = format!(
                "{} A {}",
                "ߞ".repeat(127),
                letter.to_string().repeat(count / 2)
            );
            mixed.push_str(&" ".repeat(1024));
            assert!(!defer(&mixed.encode_utf16().collect::<Vec<_>>()));
            mixed.push('ࡌ');
            let mixed = mixed.encode_utf16().collect::<Vec<_>>();
            assert!(defer(&mixed), "{letter}");
            assert!(!dense_fallback(mixed.len(), mixed.iter().copied()));
        }
        for letter in ['𐐀', '𝒜', '🦊', '𠀀'] {
            let text = letter.to_string().repeat(256);
            assert!(!defer(&text.encode_utf16().collect::<Vec<_>>()), "{letter}");
        }
        let mixed: Vec<_> = "ߞ ࡌ ".repeat(128).encode_utf16().collect();
        assert!(defer(&mixed));
        assert!(!defer(&['ܫ' as u16; 4095]));
        for source in [65, 97, 48, 57] {
            for syllable in [0x4e00, 0xac00] {
                let mut text = [source; 1024];
                for i in 0..31 {
                    text[i * 32 + 1] = syllable;
                }
                assert!(!defer(&text));
                text[1023] = syllable;
                assert!(defer(&text), "source {source}, label {syllable}");
            }
        }
        for phrase in ["第1区 第2区 第3区 第4区 ", "1호선 2호선 3호선 4호선 "] {
            let text: Vec<_> = phrase.repeat(80).encode_utf16().collect();
            assert!(!defer(&text[..1023]));
            assert!(defer(&text));
            assert!(!frequent(&text));
            assert!(!dense_fallback(text.len(), text.iter().copied()));
        }
        let labels: Vec<_> = "नाम Name पता Address शहर City ईमेल Email "
            .repeat(40)
            .encode_utf16()
            .collect();
        assert!(frequent(&labels));
        assert!(!defer(&labels));
        assert!(!defer(&[48; 8191]));
        assert!(!defer(
            &"12.5% 3,456.78 "
                .repeat(256)
                .encode_utf16()
                .collect::<Vec<_>>()
        ));
    }

    #[test]
    fn seeded_plain_worker_can_stop_without_replacing_system_fallback() -> Result<()> {
        let text: Vec<_> = "Latin עברית كتب ".repeat(64).encode_utf16().collect();
        unsafe {
            let f: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = super::field_format(&f)?;
            let stale = f.CreateTextLayout(&text, &format, 406., f32::MAX)?;
            let stop = Arc::new(AtomicBool::new(true));
            assert!(Table::for_text(&text, Some(&stop)).is_none());
            assert_eq!(
                measure(&f, &stale, &text, Some(&stop)).unwrap_err().code(),
                windows::Win32::Foundation::E_ABORT
            );
            let fresh = f.CreateTextLayout(&text, &format, 406., f32::MAX)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            fresh.GetMetrics(&mut metrics)?;
            assert_eq!(measure(&f, &stale, &text, None)?, metrics);
        }
        Ok(())
    }

    #[test]
    fn seeded_busy_mixed_worker_can_retire_a_measurement() -> Result<()> {
        let stop = Arc::new(AtomicBool::new(false));
        let collect = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let text = collect(&"Latin עברית كتب ".repeat(1024));
        assert_eq!(text.len(), 16_384);
        let table = Table::for_text(&text, Some(&stop)).unwrap();
        assert!(table.reuse);
        assert!(Arc::ptr_eq(table.stop.as_ref().unwrap(), &stop));
        assert!(Table::for_text(&text, None).is_none());
        assert!(Table::for_text(&text[..16_383], Some(&stop)).is_none());
        for s in [
            "עברית كتب ".repeat(2048),
            "١٢ مرحبا 42 ".repeat(2048),
            "\u{200e} עברית ".repeat(2048),
            "اتجاهשלום".repeat(2048),
            (0..2048).map(|n| format!("К{n:04} עברית ")).collect(),
            "Notes on the platform ".repeat(1024),
            (0..2048).map(|n| format!("L{n:04} עברית كتب ")).collect(),
            (0..4096)
                .map(|n| format!("L {} ", char::from_u32(0x05d0 + n % 17).unwrap()))
                .collect(),
            "A very long marker עברית ".repeat(1024),
        ] {
            assert!(Table::for_text(&collect(&s), Some(&stop)).is_none());
        }
        compare_measured(&text, Some(&stop))?;
        for phrase in ["ܫܠܡܐ مرحبا ", "ދިވެހި عربي "] {
            let text = collect(&phrase.repeat(2048));
            let table = Table::for_text(&text, Some(&stop)).expect(phrase);
            assert!(table.reuse && Arc::ptr_eq(table.stop.as_ref().unwrap(), &stop));
            compare_measured(&text, Some(&stop))?;
        }
        for (phrase, count) in [
            ("Visit بيروت  ", 1500),
            ("Μόνο עברית ", 2048),
            ("Київ بيروت ", 1500),
            ("𐐀 עברית ", 2048),
            ("ქალაქი עיר ", 1500),
        ] {
            let text = collect(&phrase.repeat(count));
            assert!(Table::for_text(&text, None).is_none());
            let table = Table::for_text(&text, Some(&stop)).expect(phrase);
            assert!(table.reuse && Arc::ptr_eq(table.stop.as_ref().unwrap(), &stop));
            compare_measured(&text, Some(&stop))?;
        }
        Ok(())
    }

    fn compare_layout(text: &[u16]) -> Result<()> {
        compare_measured(text, None)
    }

    fn compare_measured(text: &[u16], stop: Option<&Arc<AtomicBool>>) -> Result<()> {
        unsafe {
            let f: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = super::field_format(&f)?;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, 22., 17.)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            let native = f.CreateTextLayout(text, &format, 406., f32::MAX)?;
            let fast = f.CreateTextLayout(text, &format, 406., f32::MAX)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            native.GetMetrics(&mut metrics)?;
            assert_eq!(metrics, measure(&f, &fast, text, stop)?);
            fast.cast::<IDWriteTextLayout2>()?.GetFontFallback()?;
            for at in 0..=text.len() as u32 {
                for trailing in [false, true] {
                    let hit = |layout: &IDWriteTextLayout| -> Result<_> {
                        let (mut x, mut y) = (0., 0.);
                        let mut r = DWRITE_HIT_TEST_METRICS::default();
                        layout.HitTestTextPosition(at, trailing, &mut x, &mut y, &mut r)?;
                        Ok((x, y, r))
                    };
                    assert_eq!(hit(&native)?, hit(&fast)?, "unit {at}, trailing {trailing}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn seeded_local_mapping_requires_the_whole_request() -> Result<()> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let stop = Arc::new(AtomicBool::new(false));
            let table = Arc::new(Table {
                stop: Some(stop.clone()),
                reuse: true,
                ..Default::default()
            });
            let adapter =
                Local::new(&factory, &table).expect("system font fallback with axis support");
            let query = adapter.to_interface::<IDWriteFontFallback1>();
            let base: &IDWriteFontFallback = &query;
            let call = |s: &str, at, n, weight| -> Result<_> {
                let text = s.encode_utf16().collect::<Vec<_>>();
                let source = super::capture(&text).to_interface::<IDWriteTextAnalysisSource>();
                let mut length = 0;
                let mut font = None;
                let mut scale = 0.;
                base.MapCharacters(
                    &source,
                    at,
                    n,
                    None,
                    w!("Segoe UI"),
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    &mut length,
                    &mut font,
                    &mut scale,
                )?;
                Ok((length, font.map(|f| f.CreateFontFace()).transpose()?, scale))
            };
            let count = || table.by_text.lock().unwrap().len();
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            call("かき", 1, 1, normal)?;
            call("かき", 0, 1, normal)?;
            call("abcdefghijklmnopq", 0, 17, normal)?;
            assert_eq!(count(), 0);
            let regular = call("A", 0, 1, normal)?;
            assert_eq!(count(), 1);
            // Mark the entry so a cache miss cannot pass as reuse.
            let marker = regular.2 + 10.;
            table
                .by_text
                .lock()
                .unwrap()
                .get_mut(&Lookup {
                    text: Box::new([65]),
                    weight: normal.0,
                    style: DWRITE_FONT_STYLE_NORMAL.0,
                })
                .unwrap()
                .scale = marker;
            assert_eq!(call("A", 0, 1, normal)?.2, marker);
            assert_ne!(call("A", 0, 1, DWRITE_FONT_WEIGHT_BOLD)?.2, marker);
            assert_eq!(count(), 2, "bold and regular must both stay reusable");
            assert_eq!(call("A", 0, 1, normal)?.2, marker);
            assert_ne!(call("AB", 0, 1, normal)?.2, marker);
            assert_ne!(call("BA", 1, 1, normal)?.2, marker);
            assert_ne!(call("き", 0, 1, normal)?.2, marker);
            assert_eq!(count(), 3);
            for i in 0..1050 {
                call(&i.to_string(), 0, i.to_string().len() as u32, normal)?;
            }
            assert_eq!(count(), 1024);
            stop.store(true, Relaxed);
            assert_eq!(
                call("A", 0, 1, normal).unwrap_err().code(),
                windows::Win32::Foundation::E_ABORT
            );
            drop(table);
            assert_eq!(call("A", 0, 1, normal)?, regular);
            assert!(adapter.table.upgrade().is_none());
        }
        Ok(())
    }

    #[test]
    fn seeded_emoji_fallback_keeps_sequences_and_caret_positions() -> Result<()> {
        for phrase in [
            "✈️❤️☝🏻☘️",
            "🇺🇦❤️🇬🇧❤️",
            "🇨🇦🇯🇵🇺🇸🇨🇳🏴‍☠️",
            "👍👍🏾👍🏻❤️🎶🤝",
            "🙂❤️",
            "👩🏽‍🚀🇳🇿🦊👨‍👩‍👧‍👦",
            "我該怎樣說🍡😊🍡❤️🍡",
        ] {
            let text = phrase.repeat(288).encode_utf16().collect::<Vec<_>>();
            assert!(dense_fallback(text.len(), text.iter().copied()), "{phrase}");
            compare_layout(&text)?;
        }
        let face = "🦊".repeat(16);
        for (insert, expected) in [
            ("", Some(32)),
            ("\u{200d}🦊", Some(35)),
            ("\u{fe0f}", Some(33)),
            ("🏽", Some(34)),
            ("❤️", Some(32)),
            ("\u{200d}❤️", Some(35)),
            ("🇳🇿🇳🇿🇳🇿", Some(44)),
            ("🇳🇿", Some(36)),
            ("e\u{301}", Some(36)),
            ("👨‍👩‍👧‍👦", Some(32)),
            ("\u{200d}👨‍👩‍👧‍👦", Some(44)),
        ] {
            let text: Vec<_> = format!("{face}{insert}{face}").encode_utf16().collect();
            let source = super::capture(&text).to_interface::<IDWriteTextAnalysisSource>();
            assert_eq!(
                unsafe { prefix(&source, 0, text.len() as u32, 32) },
                expected,
                "{insert:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn seeded_short_picture_searches_keep_local_carets() -> Result<()> {
        for (phrase, repeats) in [
            ("불🔥떡🍡호랑이🐯콩🌱", 55),
            ("さ🍣な🍡か🦊", 64),
            ("英🇬🇧日🇯🇵韓🇰🇷米🇺🇸", 40),
            ("春夏🌱秋冬❄️", 90),
            ("👍👍🏾👍🏻❤️🎶🤝", 32),
        ] {
            let mut text: Vec<_> = phrase.repeat(repeats).encode_utf16().collect();
            for tail in ["", "W", "X"] {
                text.extend(tail.encode_utf16());
                assert!(
                    Table::for_text(&text, None).is_some_and(|t| t.dense),
                    "{phrase}"
                );
                assert!(!defer_layout(text.len(), text.iter().copied()));
                compare_layout(&text)?;
            }
        }
        let short = "🦊".repeat(255) + "X";
        assert!(!dense_fallback(511, short.encode_utf16()));
        Ok(())
    }

    #[test]
    fn seeded_pictures_can_end_a_search_before_an_east_asian_label() -> Result<()> {
        for (phrase, expected) in [
            ("春🌱夏🌞秋🍁冬❄️", 33),
            ("英🇬🇧日🇯🇵韓🇰🇷米🇺🇸", 35),
            ("和👩🏽‍🔬中🧑🏻‍🌾水🏊🏿", 37),
            ("さ🍣な🍡か🦊", 33),
            ("불🔥떡🍡호랑이🐯콩🌱", 34),
            ("〇。❤️，🦊。手☝🏻。", 33),
        ] {
            let s = phrase.repeat(120) + "WX";
            let text: Vec<_> = s.encode_utf16().collect();
            assert!(dense_fallback(text.len(), text.iter().copied()), "{phrase}");
            let source = super::capture(&text).to_interface::<IDWriteTextAnalysisSource>();
            assert_eq!(
                unsafe { prefix(&source, 0, text.len() as u32, 32) },
                Some(expected),
                "{phrase}"
            );
            compare_layout(&text)?;
        }
        assert!(!dense_fallback(1024, [0xac00; 1024].into_iter()));
        Ok(())
    }

    #[test]
    fn seeded_fallback_widens_a_request_before_asking_for_the_whole_paragraph() -> Result<()> {
        let text: Vec<_> = "🦊".repeat(400).encode_utf16().collect();
        let source = super::capture(&text).to_interface::<IDWriteTextAnalysisSource>();
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            factory.GetSystemFontCollection(&mut fonts, false)?;
            let font = fonts.unwrap().GetFontFamily(0)?.GetFont(0)?;
            for (length, expected, accepted) in [
                (24, vec![32], true),
                (25, vec![32, 128], true),
                (121, vec![32, 128, 512], true),
                (505, vec![32, 128, 512], false),
                (0, vec![32], false),
            ] {
                let mut calls = Vec::new();
                let result = short_mapping(&source, 0, text.len() as u32, |n| {
                    calls.push(n);
                    Ok(Mapping {
                        length: length.min(n),
                        font: Some(font.clone()),
                        scale: 1.,
                    })
                });
                assert_eq!(calls, expected);
                assert_eq!(result.map(|m| m.length), accepted.then_some(length));
            }
        }
        Ok(())
    }

    #[test]
    fn seeded_han_query_preserves_context_and_retries_a_long_run() -> Result<()> {
        let prose = "我在帮助打磨一个应用程序。希望它能帮助每个人。".repeat(56);
        let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let dense = units(&prose);
        assert!(dense_fallback(dense.len(), dense.iter().copied()));
        assert!(!dense_fallback(1023, dense.iter().copied().take(1023)));
        assert!(!dense_fallback(
            1024,
            [0x4e00; 682].into_iter().chain([65; 342])
        ));
        assert!(dense_fallback(
            1024,
            [0x4e00; 683].into_iter().chain([65; 341])
        ));
        compare_layout(&dense)?;
        let uniform = "漢".repeat(128);
        let mut samples = vec![
            (prose, Some(32)),
            (uniform.clone(), Some(32)),
            ("🦊".repeat(48), Some(32)),
            ("✈️❤️☝🏻☘️".repeat(96), Some(34)),
            ("🇨🇦🇯🇵🇺🇸🇨🇳🏴‍☠️".repeat(32), Some(37)),
            ("🦊".repeat(145) + &"❤️".repeat(150), Some(32)),
            ("X".to_owned() + &"🦊".repeat(48), Some(33)),
            ("👍👍🏾👍🏻❤️🎶🤝".repeat(8), Some(32)),
        ];
        for insert in [
            "。",
            "👩🏽‍🚀",
            "\u{e0100}",
            "\u{301}",
            "\u{200d}",
            "X",
            "12345678",
        ] {
            let cut = 33 + insert.encode_utf16().count() as u32;
            let sample = "漢".repeat(32) + insert + &uniform;
            samples.push((sample, Some(cut)));
        }
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let table = Table::for_text(&dense, None).unwrap();
            assert!(table.dense && !table.reuse);
            let local = Local::new(&factory, &table).unwrap();
            let adapter = local.to_interface::<IDWriteFontFallback1>();
            for (s, expected) in samples {
                let text = units(&s);
                let source = super::capture(&text).to_interface::<IDWriteTextAnalysisSource>();
                let n = text.len() as u32;
                assert_eq!(prefix(&source, 0, n, 32), expected);
                assert_eq!(prefix(&source, 0, 40, 32), None);
                for at in [0, 1] {
                    let call = |fallback: &IDWriteFontFallback| -> Result<_> {
                        let mut length = 0;
                        let mut font = None;
                        let mut scale = 0.;
                        fallback.MapCharacters(
                            &source,
                            at,
                            n - at,
                            None,
                            w!("Segoe UI"),
                            DWRITE_FONT_WEIGHT_NORMAL,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            &mut length,
                            &mut font,
                            &mut scale,
                        )?;
                        Ok((length, font.map(|f| f.CreateFontFace()).transpose()?, scale))
                    };
                    assert_eq!(call(&adapter)?, call(&local.system)?);
                }
            }
            assert!(table.by_text.lock().unwrap().is_empty());
        }
        Ok(())
    }
}

#[path = "../../src/tsf/viewport/runs.rs"]
mod runs;

#[test]
fn seeded_wrapped_selection_queries_only_the_rows_near_the_clip() -> Result<()> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        for scale in [1., 1.25, 1.5, 2.] {
            let pitch = (22.0_f32 * scale).round();
            let format = factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                16. * scale,
                w!(""),
            )?;
            format.SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                pitch,
                (17. * scale).round(),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            for phrase in [
                "Latin עברית كتب ",
                "אL",
                "👩🏾‍🔬東京 e\u{301} \u{2067}علامات\u{2069} הַיוֹם ",
                " \tअक्षि\u{2028}a\u{ad}bc ",
            ] {
                let text: Vec<_> = (phrase.repeat(1024) + "Z").encode_utf16().collect();
                let layout = factory.CreateTextLayout(&text, &format, 219.5 * scale, f32::MAX)?;
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                let length = text.len() as u32;
                let height = 4. * pitch + 3.;
                for top in [
                    0.,
                    -pitch + 1.,
                    -(metrics.height / 2.).round() + 2.,
                    height - metrics.height,
                ] {
                    let y = top..top + metrics.height;
                    let check = |at: std::ops::Range<u32>| -> Result<_> {
                        let (all, full_cut) =
                            runs::query(&layout, at.clone(), 0., y.clone(), None)?;
                        let (near, cut) =
                            runs::query(&layout, at, 0., y.clone(), Some((height, pitch)))?;
                        let visible =
                            |h: &&DWRITE_HIT_TEST_METRICS| h.top < height && h.top + h.height > 0.;
                        assert!(
                            all.iter().filter(visible).eq(near.iter().filter(visible)),
                            "different visible runs for {phrase:?} at {scale}x, y={top}"
                        );
                        assert!(!full_cut);
                        Ok((all.len(), near, cut))
                    };
                    let (total, hits, cut) = check(0..length)?;
                    assert!(
                        cut && hits.len() * 2 < total,
                        "requested {} of {total} runs for {phrase:?} at {scale}x, y={top}",
                        hits.len()
                    );
                    let middle = hits
                        .iter()
                        .find(|h| h.top >= pitch && h.top < height)
                        .unwrap();
                    let start = middle.textPosition;
                    let end = start + middle.length;
                    check(0..end)?;
                    check(start..length)?;
                    assert!(!check(start..end)?.2);
                    let outside = if top == 0. { length - 1..length } else { 0..1 };
                    check(outside)?;
                }
            }
        }
        Ok(())
    }
}

#[test]
fn seeded_distant_points_follow_whole_clusters() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let prefix = "The quick brown fox jumps over the lazy dog. ".repeat(24_000);
    for (units, scale) in [(65_536, 1.5), (131_072, 1.25), (1_048_576, 1.5)] {
        let format = suffix::format(&factory, scale)?;
        let tail = format!(" {} {} 🦊W 🇬🇧 𞤀𞤁𞤂", "WXza".repeat(6), "e\u{301}w".repeat(6));
        let text: Vec<_> = (prefix[..units].to_owned() + &tail)
            .encode_utf16()
            .collect();
        let layout = unsafe {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            factory.CreateTextLayout(&text, &format, 32_000_000., f32::MAX)?
        };
        for at in units..text.len() {
            let (_, _, cell) = suffix::caret(&layout, at, false, 0, 0.)?;
            if cell.textPosition as usize != at || cell.width <= 0. {
                continue;
            }
            let y = cell.top + cell.height / 2.;
            for x in [cell.left, cell.left + cell.width] {
                // A shared edge can belong to a different directional run.
                let mut native = DWRITE_HIT_TEST_METRICS::default();
                let (mut trailing, mut inside) = (BOOL::default(), BOOL::default());
                unsafe { layout.HitTestPoint(x, y, &mut trailing, &mut inside, &mut native)? };
                let (hit, after, within) = runs::probe(&layout, x, y)?;
                assert_eq!(within, inside.as_bool());
                assert_eq!((hit.top, hit.bidiLevel), (native.top, native.bidiLevel));
                if !within || native.bidiLevel != cell.bidiLevel {
                    assert_eq!((hit, after), (native, trailing.as_bool()));
                } else if native.top == cell.top {
                    assert!(hit.left <= x && x <= hit.left + hit.width, "at {at}, x={x}");
                }
            }
            for fraction in [0.25, 0.75] {
                let x = (cell.left + cell.width * fraction).round();
                if x <= cell.left || x >= cell.left + cell.width {
                    continue;
                }
                let (hit, trailing, inside) = runs::probe(&layout, x, y)?;
                assert!(inside);
                assert_eq!(
                    (hit.textPosition, hit.length),
                    (cell.textPosition, cell.length),
                    "at {at}, x={x}"
                );
                let rtl = cell.bidiLevel % 2 != 0;
                assert_eq!(trailing, (fraction > 0.5) != rtl, "at {at}, x={x}");
            }
        }
    }
    Ok(())
}
