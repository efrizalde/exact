use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct Counter;
thread_local! {
    static LIVE: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}
fn count(blocks: isize, bytes: isize) {
    let _ = LIVE.try_with(|live| {
        let (n, size) = live.get();
        live.set((n + blocks, size + bytes));
    });
}
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            count(1, layout.size() as isize);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-1, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTER: Counter = Counter;

pub(super) fn live() -> (isize, isize) {
    LIVE.get()
}
