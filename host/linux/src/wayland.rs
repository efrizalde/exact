//! A session on a Wayland surface (LLP 1231 D6, D12): frames go to the compositor as
//! shared memory, at the density it prefers; keys, the pointer and fingers come from the
//! seat; and the loop sleeps until the display, an input or a timer needs it.
//!
//! The host draws when the compositor asks for a frame and not before, so an app whose
//! output is slowed or hidden draws at that pace.

use crate::host::{After, Calls, Host, Http};
use crate::keys::Held;
use exact_core_engine::{CoreEngine, DataPath};
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface, wl_touch,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// The pointer's first button (`BTN_LEFT` in `linux/input-event-codes.h`).
const BUTTON: u32 = 0x110;

/// What the seat reported, in the order it did, until the loop gives it to the session.
enum Input {
    /// The keys held as the keyboard arrived at the surface, or none as it left.
    Held(Vec<u32>),
    KeyDown(u32),
    KeyUp(u32),
    PointerDown(f32, f32),
    PointerUp(f32, f32),
    PointerLeave,
    Wheel(f32, f32, f32),
    TouchDown(i32, f32, f32),
    TouchMove(i32, f32, f32),
    TouchUp(i32),
    TouchCancel,
}

/// Two buffers in one pool: one the compositor may still read, one to draw the next into.
struct Buffers {
    file: std::fs::File,
    size: (u32, u32),
    each: [(wl_buffer::WlBuffer, bool); 2],
}

struct Surface {
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    buffers: Option<Buffers>,
    /// The size the compositor last asked for, until the session is laid out at it.
    asked: Option<(u32, u32)>,
    configured: bool,
    /// A `xdg_surface::Configure` was acknowledged and needs a `wl_surface.commit()`.
    pending_configure: bool,
    /// A frame is with the compositor, which has not yet asked for the next.
    waiting: bool,
    /// How many buffer pixels the compositor prefers to each of the surface's, and how
    /// many the frame it holds has.
    scale: u32,
    shown_scale: u32,
    input: Vec<Input>,
    /// The seat's devices, each while the seat has one.
    keyboard: Option<wl_keyboard::WlKeyboard>,
    mouse: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    /// Where the pointer is on the surface.
    pointer: (f32, f32),
    /// What gives the pointer its image, where the compositor has it.
    shapes: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    cursor: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    /// The key held down, by its code, and when it next repeats.
    held: Option<(u32, Instant)>,
    /// The compositor's repeat: how long a key is held before its first, and between each.
    repeat: Option<(Duration, Duration)>,
    closed: bool,
}

/// Show `host` in a window named `name` until the app closes, and say how it ended. What
/// the system gives an app beyond the display (its keyboard, the background) the app gives
/// the host before ([`Host::keyboard_with`], [`Host::leave_with`]).
pub fn run<
    C: Calls,
    H: Http,
    const DATA: bool,
    const EDITS: bool,
    const ROUTES: bool,
    const SELECT: u32,
>(
    host: &mut Host<C, H, DATA, EDITS, ROUTES, SELECT>,
    name: &str,
) -> Result<After, String>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    let refused = |what: &str, why: &dyn std::fmt::Display| {
        format!("{what}: {why}; start the app under a Wayland compositor, with WAYLAND_DISPLAY set")
    };
    let connection = Connection::connect_to_env().map_err(|e| refused("no Wayland display", &e))?;
    let (globals, mut queue) = registry_queue_init::<Surface>(&connection)
        .map_err(|e| refused("the display gave no globals", &e))?;
    let handle = queue.handle();
    let missing = |e| refused("the compositor lacks a global this host needs", &e);
    // From version 6 the compositor says the density it prefers for the surface.
    let compositor: wl_compositor::WlCompositor =
        globals.bind(&handle, 4..=6, ()).map_err(missing)?;
    let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    let base: xdg_wm_base::XdgWmBase = globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    // A display with no seat shows the app and sends it no input. From version 3 a
    // device that leaves the seat can be let go.
    let _seat: Option<wl_seat::WlSeat> = globals.bind(&handle, 3..=5, ()).ok();
    let shapes = globals.bind(&handle, 1..=1, ()).ok();
    let surface = compositor.create_surface(&handle, ());
    let shell = base.get_xdg_surface(&surface, &handle, ());
    let window = shell.get_toplevel(&handle, ());
    window.set_title(name.into());
    window.set_app_id(name.into());
    surface.commit();
    let started = Instant::now();
    host.lend_clock(Box::new(move || started.elapsed().as_secs_f64() * 1000.0))?;
    // What another thread gives the session writes a byte here, which ends the loop's wait.
    let (wake, woken) = UnixStream::pair().map_err(|e| format!("no pipe to wake the loop: {e}"))?;
    for end in [&wake, &woken] {
        end.set_nonblocking(true)
            .map_err(|e| format!("no pipe to wake the loop: {e}"))?;
    }
    host.wake_with(Box::new(move || {
        // A full pipe already holds a wake.
        let _ = (&wake).write(&[0]);
    }));
    let mut state = Surface {
        surface,
        shm,
        buffers: None,
        asked: None,
        configured: false,
        pending_configure: false,
        waiting: false,
        scale: 1,
        shown_scale: 1,
        input: Vec::new(),
        keyboard: None,
        mouse: None,
        touch: None,
        pointer: (0.0, 0.0),
        shapes,
        cursor: None,
        held: None,
        repeat: None,
        closed: false,
    };
    let lost = |e: &dyn std::fmt::Display| format!("the Wayland display was lost: {e}");
    loop {
        if state.configured && (!state.waiting || state.pending_configure) {
            if let Some(size) = state.asked.take().filter(|&size| size != host.size()) {
                host.resize(size)?;
            }
            if host.stale() || state.scale != state.shown_scale {
                state.show(host, &handle)?;
            } else if state.pending_configure {
                state.pending_configure = false;
                state.surface.commit();
            }
        }
        queue.flush().map_err(|e| lost(&e))?;
        // The wait ends at the timer's deadline or the held key's next repeat, whichever is first.
        let now = started.elapsed().as_secs_f64() * 1000.0;
        let timer = host.deadline().map(|at| (at - now).max(0.0));
        let repeat = state
            .held
            .map(|(_, at)| at.saturating_duration_since(Instant::now()).as_secs_f64() * 1000.0);
        let left = match (timer, repeat) {
            (Some(timer), Some(repeat)) => Some(timer.min(repeat)),
            (timer, repeat) => timer.or(repeat),
        };
        let wait = left.map(|left| rustix::time::Timespec {
            tv_sec: (left / 1000.0) as i64,
            tv_nsec: ((left % 1000.0) * 1e6) as _,
        });
        if let Some(reading) = queue.prepare_read() {
            let (display, mail) = {
                let fd = reading.connection_fd();
                let readable = rustix::event::PollFlags::IN;
                let mut ready = [
                    rustix::event::PollFd::new(&fd, readable),
                    rustix::event::PollFd::new(&woken, readable),
                ];
                match rustix::event::poll(&mut ready, wait.as_ref()) {
                    Ok(_) => (
                        !ready[0].revents().is_empty(),
                        !ready[1].revents().is_empty(),
                    ),
                    Err(rustix::io::Errno::INTR) => (false, false),
                    Err(e) => return Err(lost(&e)),
                }
            };
            match display {
                true => drop(reading.read().map_err(|e| lost(&e))?),
                false => drop(reading),
            }
            let mut wakes = [0; 64];
            while mail
                && (&woken)
                    .read(&mut wakes)
                    .is_ok_and(|read| read == wakes.len())
            {}
        }
        queue.dispatch_pending(&mut state).map_err(|e| lost(&e))?;
        if state.closed {
            return Ok(After::Close);
        }
        let mut after = After::Stay;
        for input in std::mem::take(&mut state.input) {
            match input {
                Input::Held(codes) => host.keys_held(&codes),
                Input::KeyDown(code) => after = host.key_down(code, false)?,
                Input::KeyUp(code) => host.key_up(code),
                Input::PointerDown(x, y) => host.pointer_down(x, y)?,
                Input::PointerUp(x, y) => host.pointer_up(x, y)?,
                Input::PointerLeave => host.pointer_leave(),
                Input::Wheel(x, y, dy) => host.wheel(x, y, dy)?,
                Input::TouchDown(id, x, y) => host.touch_down(id, x, y),
                Input::TouchMove(id, x, y) => host.touch_move(id, x, y)?,
                Input::TouchUp(id) => host.touch_up(id)?,
                Input::TouchCancel => host.touch_cancel(),
            }
            if after != After::Stay {
                break;
            }
        }
        if let (Some((code, at)), Some((_, every))) = (state.held.as_mut(), state.repeat) {
            if after == After::Stay && *at <= Instant::now() {
                after = host.key_down(*code, true)?;
                *at = Instant::now() + every;
            }
        }
        if after != After::Stay {
            return Ok(after);
        }
        // What arrived from other threads is delivered, then a timer that is due runs.
        host.settle()?;
        host.wake(started.elapsed().as_secs_f64() * 1000.0)?;
    }
}

#[cfg(test)]
mod tests;

/// The shared buffer uses little-endian XRGB words. Borrow them when the frame already matches.
fn xrgb(pixels: &[u32]) -> std::borrow::Cow<'_, [u8]> {
    if cfg!(target_endian = "little") {
        return bytemuck::cast_slice(pixels).into();
    }
    std::borrow::Cow::Owned(pixels.iter().flat_map(|p| p.to_le_bytes()).collect())
}

impl Surface {
    /// Paint the session into a buffer the compositor is not reading and commit it. With
    /// both buffers held, the frame waits for one to come back.
    fn show<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    >(
        &mut self,
        host: &mut Host<C, H, DATA, EDITS, ROUTES, SELECT>,
        handle: &QueueHandle<Self>,
    ) -> Result<(), String>
    where
        CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
    {
        let painted = host.stage();
        // A denser display is given each pixel as a square of its own pixels.
        let dense = (self.scale > 1).then(|| painted.frame.scaled(self.scale));
        let frame = dense.as_ref().unwrap_or(&painted.frame);
        let size = (frame.width, frame.height);
        let bytes = (size.0 * size.1 * 4) as usize;
        if self.buffers.as_ref().map(|b| b.size) != Some(size) {
            let fd: OwnedFd =
                rustix::fs::memfd_create("exact-frame", rustix::fs::MemfdFlags::CLOEXEC)
                    .map_err(|e| format!("no memory for the frame: {e}"))?;
            let file = std::fs::File::from(fd);
            file.set_len(2 * bytes as u64)
                .map_err(|e| format!("no memory for the frame: {e}"))?;
            let pool = self
                .shm
                .create_pool(file.as_fd(), 2 * bytes as i32, handle, ());
            let (width, height) = (size.0 as i32, size.1 as i32);
            let buffer = |index: usize| {
                let offset = (index * bytes) as i32;
                let format = wl_shm::Format::Xrgb8888;
                pool.create_buffer(offset, width, height, width * 4, format, handle, index)
            };
            let each = [(buffer(0), false), (buffer(1), false)];
            pool.destroy();
            if let Some(old) = self.buffers.replace(Buffers { file, size, each }) {
                for (buffer, _) in old.each {
                    buffer.destroy();
                }
            }
        }
        let buffers = self.buffers.as_mut().expect("the buffers were just made");
        let Some(free) = buffers.each.iter().position(|(_, held)| !held) else {
            return Ok(());
        };
        let pixels = xrgb(&frame.pixels);
        let written = buffers.file.write_all_at(&pixels, (free * bytes) as u64);
        written.map_err(|e| format!("the frame could not be written: {e}"))?;
        buffers.each[free].1 = true;
        self.surface.set_buffer_scale(self.scale as i32);
        self.shown_scale = self.scale;
        self.surface.attach(Some(&buffers.each[free].0), 0, 0);
        self.surface
            .damage_buffer(0, 0, size.0 as i32, size.1 as i32);
        self.surface.frame(handle, ());
        self.surface.commit();
        self.pending_configure = false;
        self.waiting = true;
        host.present(painted)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Surface {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Surface: ignore wl_compositor::WlCompositor);
delegate_noop!(Surface: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(Surface: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);

impl Dispatch<wl_surface::WlSurface, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &wl_surface::WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            state.scale = factor.max(1) as u32;
        }
    }
}
delegate_noop!(Surface: ignore wl_shm::WlShm);
delegate_noop!(Surface: ignore wl_shm_pool::WlShmPool);

impl Dispatch<wl_buffer::WlBuffer, usize> for Surface {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The compositor has finished with this buffer: it may be drawn into again.
        if let (wl_buffer::Event::Release, Some(buffers)) = (event, state.buffers.as_mut()) {
            for (held, busy) in &mut buffers.each {
                *busy &= held != buffer;
            }
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.waiting = false;
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Surface {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Surface {
    fn event(
        state: &mut Self,
        shell: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            shell.ack_configure(serial);
            state.configured = true;
            state.pending_configure = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // No size asked: the app keeps the size it booted at.
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                state.asked = Some((width as u32, height as u32));
            }
            xdg_toplevel::Event::Close => state.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Surface {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        else {
            return;
        };
        // A seat's devices come and go, and say so each time: one object is held for
        // each device while the seat has it, so no key or press is heard twice.
        match (
            has.contains(wl_seat::Capability::Keyboard),
            state.keyboard.take(),
        ) {
            (true, held) => {
                state.keyboard = held.or_else(|| Some(seat.get_keyboard(handle, ())));
            }
            (false, Some(gone)) => {
                gone.release();
                state.held = None;
                state.input.push(Input::Held(Vec::new()));
            }
            (false, None) => {}
        }
        match (
            has.contains(wl_seat::Capability::Pointer),
            state.mouse.take(),
        ) {
            (true, None) => {
                let pointer = seat.get_pointer(handle, ());
                let shapes = state.shapes.as_ref();
                state.cursor = shapes.map(|shapes| shapes.get_pointer(&pointer, handle, ()));
                state.mouse = Some(pointer);
            }
            (true, held) => state.mouse = held,
            (false, Some(gone)) => {
                if let Some(cursor) = state.cursor.take() {
                    cursor.destroy();
                }
                gone.release();
                state.input.push(Input::PointerLeave);
            }
            (false, None) => {}
        }
        match (has.contains(wl_seat::Capability::Touch), state.touch.take()) {
            (true, held) => state.touch = held.or_else(|| Some(seat.get_touch(handle, ()))),
            (false, Some(gone)) => {
                gone.release();
                state.input.push(Input::TouchCancel);
            }
            (false, None) => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // A key is its Linux code, whatever the keymap prints on it: a keypad's table names
        // codes, and a keyboard is read as a US one (D10).
        match event {
            wl_keyboard::Event::Key {
                key: code,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                state.input.push(Input::KeyDown(code));
                // A modifier does not repeat, and does not end the repeat of the key held.
                if Held::bit(code).is_none() {
                    let first = state.repeat.map(|(first, _)| first);
                    state.held = first.map(|first| (code, Instant::now() + first));
                }
            }
            wl_keyboard::Event::Key { key: code, .. } => {
                state.input.push(Input::KeyUp(code));
                if state.held.is_some_and(|(held, _)| held == code) {
                    state.held = None;
                }
            }
            // A rate of none turns repeat off.
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat = (rate > 0).then(|| {
                    let first = Duration::from_millis(delay.max(0) as u64);
                    (first, Duration::from_secs_f64(1.0 / f64::from(rate)))
                });
            }
            wl_keyboard::Event::Enter { keys, .. } => {
                let (codes, _) = keys.as_chunks::<4>();
                let held = codes.iter().copied().map(u32::from_ne_bytes).collect();
                state.input.push(Input::Held(held));
            }
            wl_keyboard::Event::Leave { .. } => {
                state.held = None;
                state.input.push(Input::Held(Vec::new()));
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (x, y) = state.pointer;
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                state.pointer = (surface_x as f32, surface_y as f32);
                // The pointer has no image over a surface until the surface gives it one.
                if let Some(cursor) = &state.cursor {
                    cursor.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
                }
            }
            wl_pointer::Event::Leave { .. } => {
                state.input.push(Input::PointerLeave);
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.pointer = (surface_x as f32, surface_y as f32),
            wl_pointer::Event::Button {
                button: BUTTON,
                state: WEnum::Value(pressed),
                ..
            } => state.input.push(match pressed {
                wl_pointer::ButtonState::Pressed => Input::PointerDown(x, y),
                _ => Input::PointerUp(x, y),
            }),
            // The wheel's turn is a length on the surface, down when positive.
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => state.input.push(Input::Wheel(x, y, value as f32)),
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for Surface {
    fn event(
        state: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.input.push(match event {
            wl_touch::Event::Down { id, x, y, .. } => Input::TouchDown(id, x as f32, y as f32),
            wl_touch::Event::Motion { id, x, y, .. } => Input::TouchMove(id, x as f32, y as f32),
            wl_touch::Event::Up { id, .. } => Input::TouchUp(id),
            wl_touch::Event::Cancel => Input::TouchCancel,
            _ => return,
        });
    }
}
