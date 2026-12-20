//! OLE drag and drop (IDropTarget): the shell reports a file drag
//! entering, moving over, leaving, and dropping on the window, so
//! dragenter/dragover/dragleave reach the plan while the drag is
//! still in flight. WM_DROPFILES only ever reported the drop.
//!
//! The COM interfaces are spelled out as vtables: windows-sys
//! carries the registration calls but not the interfaces. Only
//! CF_HDROP file drags are accepted; anything else is refused with
//! DROPEFFECT_NONE and dispatches nothing.
use super::{Input, Port};
use std::ffi::c_void;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    System::{Com::*, Ole::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

const S_OK: i32 = 0;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
/// MK_LBUTTON | MK_RBUTTON | MK_MBUTTON in the key state OLE passes.
const MK_BUTTONS: u32 = 0x0001 | 0x0002 | 0x0010;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const IID_IUNKNOWN: Guid = Guid {
    data1: 0x0000_0000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
};
const IID_IDROPTARGET: Guid = Guid {
    data1: 0x0000_0122,
    ..IID_IUNKNOWN
};

/// The IDataObject vtable slots this host calls: GetData after
/// QueryInterface/AddRef/Release. The rest are never called.
#[repr(C)]
#[allow(dead_code)] // layout the shell reads
struct DataObjectVTable {
    query_interface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> i32,
}

#[repr(C)]
struct DataObject {
    vtable: *const DataObjectVTable,
}

#[repr(C)]
#[allow(dead_code)] // layout the shell reads
struct DropTargetVTable {
    query_interface: unsafe extern "system" fn(*mut Target, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut Target) -> u32,
    release: unsafe extern "system" fn(*mut Target) -> u32,
    drag_enter:
        unsafe extern "system" fn(*mut Target, *mut DataObject, u32, POINTL, *mut u32) -> i32,
    drag_over: unsafe extern "system" fn(*mut Target, u32, POINTL, *mut u32) -> i32,
    drag_leave: unsafe extern "system" fn(*mut Target) -> i32,
    drop: unsafe extern "system" fn(*mut Target, *mut DataObject, u32, POINTL, *mut u32) -> i32,
}

/// The registered drop target. OLE holds one reference from
/// RegisterDragDrop until RevokeDragDrop; the window thread owns
/// the object and frees it after revoking, so the count is only
/// bookkeeping for the shell's own AddRef/Release pairs.
#[repr(C)]
pub struct Target {
    vtable: *const DropTargetVTable,
    refs: u32,
    hwnd: HWND,
    /// Paths of the drag in flight, read at DragEnter. DragOver
    /// and DragLeave carry no data object, so they reuse these.
    files: Vec<String>,
}

static VTABLE: DropTargetVTable = DropTargetVTable {
    query_interface,
    add_ref,
    release,
    drag_enter,
    drag_over,
    drag_leave,
    drop,
};

impl Target {
    pub fn new(hwnd: HWND) -> Box<Self> {
        Box::new(Self {
            vtable: &VTABLE,
            refs: 1,
            hwnd,
            files: Vec::new(),
        })
    }

    /// Post one drag input to the engine, aimed at the targets
    /// visible now, as the window procedure's inputs are.
    fn post(&self, input: Input) {
        let port = unsafe { GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *const Port };
        if port.is_null() {
            return;
        }
        let (tx, targets) = unsafe { ((*port).tx.clone(), (*port).targets.clone()) };
        if tx.try_send(targets.capture(input)).is_err() {
            unsafe { PostQuitMessage(2) };
        }
    }

    /// Screen point to client coordinates, where the engine's
    /// hit-testing lives.
    fn client(&self, point: POINTL) -> (i32, i32) {
        let mut point = POINT {
            x: point.x,
            y: point.y,
        };
        unsafe { ScreenToClient(self.hwnd, &mut point) };
        (point.x, point.y)
    }
}

unsafe extern "system" fn query_interface(
    this: *mut Target,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    *out = std::ptr::null_mut();
    if iid.is_null() || (*iid != IID_IUNKNOWN && *iid != IID_IDROPTARGET) {
        return E_NOINTERFACE;
    }
    (*this).refs += 1;
    *out = this.cast();
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut Target) -> u32 {
    (*this).refs += 1;
    (*this).refs
}

unsafe extern "system" fn release(this: *mut Target) -> u32 {
    (*this).refs = (*this).refs.saturating_sub(1);
    (*this).refs
}

/// The paths a data object carries as CF_HDROP, or None when it
/// carries no files. The medium is released before returning.
unsafe fn files_of(data: *mut DataObject) -> Option<Vec<String>> {
    if data.is_null() {
        return None;
    }
    let format = FORMATETC {
        cfFormat: CF_HDROP,
        ptd: std::ptr::null_mut(),
        dwAspect: 1, // DVASPECT_CONTENT
        lindex: -1,
        tymed: 1, // TYMED_HGLOBAL
    };
    let mut medium = STGMEDIUM::default();
    let get_data = (*(*data).vtable).get_data;
    if get_data(data.cast(), &format, &mut medium) != S_OK || medium.u.hGlobal.is_null() {
        return None;
    }
    let drop = medium.u.hGlobal as HDROP;
    let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
    let mut files = Vec::new();
    for index in 0..count {
        let len = DragQueryFileW(drop, index, std::ptr::null_mut(), 0);
        let mut buf = vec![0u16; len as usize + 1];
        DragQueryFileW(drop, index, buf.as_mut_ptr(), buf.len() as u32);
        files.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    // ReleaseStgMedium frees the handle and the release object,
    // when the source set one.
    ReleaseStgMedium(&mut medium);
    (!files.is_empty()).then_some(files)
}

/// Copy is the only effect a file drag gets here; the plan reads
/// the paths, it never moves the source files.
fn effect(keys: u32, allowed: *mut u32, files: bool) -> i32 {
    let offered = unsafe { *allowed };
    let effect = if files && keys & MK_BUTTONS != 0 && offered & DROPEFFECT_COPY != 0 {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    };
    unsafe { *allowed = effect };
    S_OK
}

unsafe extern "system" fn drag_enter(
    this: *mut Target,
    data: *mut DataObject,
    keys: u32,
    point: POINTL,
    allowed: *mut u32,
) -> i32 {
    let target = &mut *this;
    target.files = files_of(data).unwrap_or_default();
    if !target.files.is_empty() {
        let (x, y) = target.client(point);
        target.post(Input::DragOver(x, y, target.files.clone()));
    }
    effect(keys, allowed, !target.files.is_empty())
}

unsafe extern "system" fn drag_over(
    this: *mut Target,
    keys: u32,
    point: POINTL,
    allowed: *mut u32,
) -> i32 {
    let target = &*this;
    if !target.files.is_empty() {
        let (x, y) = target.client(point);
        target.post(Input::DragOver(x, y, target.files.clone()));
    }
    effect(keys, allowed, !target.files.is_empty())
}

unsafe extern "system" fn drag_leave(this: *mut Target) -> i32 {
    let target = &mut *this;
    if !target.files.is_empty() {
        let files = std::mem::take(&mut target.files);
        target.post(Input::DragLeave(files));
    }
    S_OK
}

unsafe extern "system" fn drop(
    this: *mut Target,
    data: *mut DataObject,
    keys: u32,
    point: POINTL,
    allowed: *mut u32,
) -> i32 {
    let target = &mut *this;
    // The drop's own data object is authoritative; the paths read
    // at DragEnter are the fallback.
    let files = files_of(data).unwrap_or_else(|| std::mem::take(&mut target.files));
    target.files.clear();
    let accepted = !files.is_empty();
    if accepted {
        let (x, y) = target.client(point);
        target.post(Input::DropFiles(x, y, files));
    }
    effect(keys, allowed, accepted)
}
