use super::*;

#[test]
fn seeded_color_label_keeps_the_card_and_clips_to_one_line() -> Result<()> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let surface = factory
            .GetGdiInterop()?
            .CreateBitmapRenderTarget(None, 200, 120)?;
        let dc = surface.GetMemoryDC();
        let target = Line::software_target()?;
        let view = Viewport {
            pixels: (200, 120),
            dpi: 144,
        };
        let mut item = Label {
            area: Rect {
                x: 8,
                y: 8,
                w: 108,
                h: 48,
            },
            text: "🟩".into(),
            size: 28.,
            color: 0x122c37ff,
        };
        let area = view.physical(item.area);
        let paper = COLORREF(0xe3edde);
        let brush = CreateSolidBrush(paper);
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 120,
        };
        assert_ne!(FillRect(dc, &bounds, brush), 0);
        DeleteObject(brush.into()).ok()?;
        label(dc, &item, view, &factory, &target)?;
        let mut green = 0;
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let [r, g, b, _] = GetPixel(dc, x, y).0.to_le_bytes();
                if g.saturating_sub(r) > 40 && g.saturating_sub(b) > 40 {
                    green += 1;
                }
            }
        }
        assert_eq!(GetPixel(dc, area.right - 1, area.top), paper);
        assert!(
            green > 100,
            "expected a green square, found {green} green pixels"
        );

        let compare = |item: &Label| -> Result<Vec<COLORREF>> {
            let brush = CreateSolidBrush(paper);
            assert_ne!(FillRect(dc, &bounds, brush), 0);
            DeleteObject(brush.into()).ok()?;
            label(dc, item, view, &factory, &target)?;
            Ok((area.top..area.bottom)
                .flat_map(|y| (area.left..area.right).map(move |x| GetPixel(dc, x, y)))
                .collect())
        };
        item.text = "A B".into();
        let plain = compare(&item)?;
        assert!(plain.iter().any(|p| *p != paper));
        item.text = "A\nB".into();
        assert!(compare(&item)? == plain);
        item.text = "M".repeat(64);
        label(dc, &item, view, &factory, &target)?;
        for x in 0..bounds.right {
            assert_eq!(GetPixel(dc, x, area.bottom), paper);
        }
        for y in 0..bounds.bottom {
            assert_eq!(GetPixel(dc, area.right, y), paper);
        }
        item.area.x = -15;
        item.area.w = 512;
        let _ = compare(&item)?;
        let size = target.GetPixelSize();
        assert_eq!(size.width, 200);
        Ok(())
    }
}
