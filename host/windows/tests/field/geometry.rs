use exact_windows_editor::tsf::Binding;
use std::{cell::Cell, rc::Rc};
use windows::core::{implement, Interface, BOOL};
use windows::{
    core::Result,
    Win32::{Foundation::*, UI::TextServices::*},
};

type GlyphHit = (RECT, bool, Option<i32>);

#[implement(ITfEditSession)]
struct Query {
    context: ITfContext,
    index: i32,
    length: i32,
    result: Rc<Cell<Option<GlyphHit>>>,
}

impl ITfEditSession_Impl for Query_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        unsafe {
            let range = self.context.GetStart(cookie)?;
            range
                .cast::<ITfRangeACP>()?
                .SetExtent(self.index, self.length)?;
            let view = self.context.GetActiveView()?;
            let mut rect = RECT::default();
            let mut clipped = BOOL::default();
            view.GetTextExt(cookie, &range, &mut rect, &mut clipped)?;
            let hit = if self.length == 1 && rect.right > rect.left {
                let point = POINT {
                    x: rect.left + 1,
                    y: (rect.top + rect.bottom) / 2,
                };
                let hit: ITfRangeACP = view.GetRangeFromPoint(cookie, &point, 0)?.cast()?;
                let (mut start, mut len) = (-1, -1);
                hit.GetExtent(&mut start, &mut len)?;
                Some(start)
            } else {
                None
            };
            self.result.set(Some((rect, clipped.as_bool(), hit)));
        }
        Ok(())
    }
}

pub(super) fn query(binding: &Binding, index: i32) -> Result<GlyphHit> {
    query_span(binding, index, 1)
}

pub(super) fn query_span(binding: &Binding, index: i32, length: i32) -> Result<GlyphHit> {
    let result = Rc::new(Cell::new(None));
    let request: ITfEditSession = Query {
        context: binding.context().clone(),
        index,
        length,
        result: result.clone(),
    }
    .into();
    unsafe {
        binding
            .context()
            .RequestEditSession(binding.client(), &request, TF_ES_SYNC | TF_ES_READ)?
            .ok()?;
    }
    Ok(result.get().unwrap())
}
