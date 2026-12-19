# LLP 1231: The Linux host paints the scene in whole pixels, first on the Flipper One's panel

**Type:** RFC
**Status:** Draft, 2026-12-08
**Systems:** the Linux host (`host/linux`, crate `exact-linux`), the panel monitor and the Notes desktop trial
**Scope:** The Linux alpha waiver in `rules/DEFERRED.md` covers staged desktop work and focused checks. No beta lane depends on it.
**Governs:** `host/linux/`, `apps/panel-monitor/`, `loop/tables/units/linux-host.toml`, `loop/tables/units/panel-monitor.toml`
**Related:** LLP 1172.023 (the painted host; step 9, the desktop window); LLP 1211 (the terminal host, whose engine doors this host uses); LLP 1115.001.003 (D3, D4: a device with no pointer); LLP 1015 (exact2's Linux host, whose key map and input cases this host takes); LLP 1177.010 (W1 to W10); LLP 1207 (D8, scope); P1, P9, P11, P12, P13, P18

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1231/pixels` | Where exact2's CPU painter drew a flat colour this host draws that colour, and where it blended an edge this host draws a flat colour beside it (D3). | `cargo test -p exact-linux --test pixels frames_agree_with_exact2s_cpu_painter` | holds |
| `1231/corner-cut` | The first and last pixel centres on each rounded row are inside the ellipse even when the visible corner is a small part of the box (D3). | `cargo test -p exact-linux --test pixels seeded_corner_cuts` | holds |
| `1231/compact-fill` | A desktop ground stored in one word agrees with a full image on reads, export, scaling and subsequent drawing (D3). | `cargo test -p exact-linux --test pixels seeded_compact_fill` | holds |
| `1231/remote` | The arrows move the focus by the rules of LLP 1115.001.003 D4, on the cases exact2 holds its own remote to (D4). | `cargo test -p exact-linux --test remote` | holds |
| `1231/shown` | A key reaches only what the presented frame shows (D2). | `cargo test -p exact-linux --test session a_button_not_yet_shown_takes_no_key` | holds |
| `1231/acknowledged` | A revision is acknowledged when its frame is presented, and what changes before that arrives as one revision afterwards (D2). | `cargo test -p exact-linux --test session changes_made_while_a_frame_is_on_its_way_arrive_after_it` | holds |
| `1231/frame-work` | A frame walks each node of the scene once, and one is due only when the session changed (D3, W10). | `cargo test -p exact-linux --test session a_frame_visits_each_node_once` | holds |
| `1231/late-answer` | An app function's answer given later, from another thread, reaches the page, and one dropped without being given fails its call (D8). | `cargo test -p exact-linux --test answers` | holds |
| `1231/keyboard` | On a keypad, Ok on a field asks the system's keyboard and types what it gives (D8). | `cargo test -p exact-linux --test keyboard` | holds |
| `1231/leave` | A keypad's Back with no step left asks the system to take the app to the background, and the app keeps running only where it did; a keyboard's Back asks nothing (D4). | `cargo test -p exact-linux --test session back_with_no_step_left_asks_the_system_to_leave` | holds |
| `1231/pictures` | An image shows the picture the app gives for its source, a new one replaces it, and the app is not asked for an image that is gone (D9). | `cargo test -p exact-linux --test pictures` | holds |
| `1231/typing` | A keyboard's keys type into the focused field, move the focus with Tab, press with Enter and Space, and answer a button's chord with exactly its modifiers, on exact2's keyboard cases (D10). | `cargo test -p exact-linux --test typing` | holds |
| `1231/pointer` | A click presses the topmost control it went down and came up on, a tap may drift within the slop, a pan scrolls and presses nothing, and the wheel moves the innermost scroller that can move, on exact2's touch cases (D11). | `cargo test -p exact-linux --test pointer` | holds |
| `1231/scale` | A denser display is given each pixel of the frame as a square of its own pixels (D12). | `cargo test -p exact-linux --test pixels a_denser_display_shows_each_pixel_as_a_square` | holds |
| `1231/monitor` | The System Monitor runs on the panel from Contract source and the machine's own files, takes the panel's buttons by their key codes, and asks the system interface in its own form (D7, D8). | `cargo test -p panel-monitor` | holds |

## Summary

The Flipper One is a Linux computer with a 256 by 144 pixel greyscale panel, a D-pad, a Back key and five soft keys, and no pointer. Its system interface hosts each app as an ordinary Wayland client on an output of the app's own, reads the app's frames from that output and sends the app its keys as a keyboard's.

This document adds a Linux host, first for that panel. One session's scene is painted by the CPU into a frame of whole pixels, shown on a Wayland surface or kept as a frame with no display. The painter is small because a small display asks little: no antialiasing, one bitmap font, no input method.

The host takes what any Linux display gives: a keyboard to type on (D10), a keypad (D4), a pointer and a finger (D11), and a display denser than one pixel to a pixel (D12). These are the same for a panel, a kiosk and a window, so one host holds them. What one device's system gives its apps beyond the display (which key code is which key of its keypad, an on-screen keyboard, the background) the app gives the host, so the host names no device. The Flipper One's is in its first app (D7, D8).

It is the first slice of Linux, not the desktop window of LLP 1172.023 step 9, which stays as that document plans it. The two share the engine's doors and the scene's reader. A desktop window adds what this host does not have: a text stack with shaping, an accessibility tree, text editing with a caret that moves and a selection, and a GPU renderer.

## 1. What the panel gives an app

These are the system interface's own rules, from its guide to writing an app (`docs/apps.md` in `github.com/flipperdevices/flipctl-slint`).

- **Display.** The app draws a Wayland surface of 256 by 144 pixels. The panel shows eight bits of grey a pixel, so a colour is seen as its luma. The interface can paint its status bar over the top 13 rows.
- **Keys.** The D-pad arrives as the arrow keys, its centre as Enter, Back as Backspace, and the five soft keys as Z, X, C, V and B. The first soft key's legend is Esc.
- **Back** is one step back. On an app's first screen it sends the app to the background, where it keeps running. **Esc** does what its label says; the interface's own framework closes the app on an Esc that the app's handler leaves.
- **Requests.** The app asks the interface for the background, its on-screen keyboard, or a piece of hardware over a socket named in `FLIPCTL_SOCKET`, in HTTP's form.
- **Everything else** is Linux's: files under `/proc` and `/sys`, sockets, and device nodes.

## 2. The design

- **D1. CPU display and Linux surface.** `exact-linux` holds the session driver,
  CPU painter, bitmap font and keys. The Windows comparison arm (LLP 1197)
  shares those parts. Only Linux builds include the Wayland surface.
- **D2. The engine's doors, and input against what was shown.**
  - The host drives `CoreEngine` as the terminal host does: turns run until idle, calls and HTTP work are answered through `deliver`, and a revision is taken with its companion (`take_revision_with_terminal`), which carries the facts the scene's core tables do not: ids, opacity, overflow extents, open dialogs, whether a node has handlers.
  - The display has no reader for past turns. Once the engine is idle,
    discard all but its newest turn. Check that turn numbers advance,
    the draft reflects each edit and presenting the pending frame
    releases the latest revision in
    [the display test](../host/linux/src/host/stage.rs).
  - Before taking a revision, measure any new or resized windowed list against its actual viewport. The first frame fills that viewport even when the initial row count was too small (`seeded_windowed_rows_fill_the_first_and_resized_viewport`).
  - The style column is `Neutral`.
  - The Windows CPU trial registers each window with the same `ExactApp`
    before opening its URL. Each display takes a distinct session ID.
    Dropping the engine removes the registration and its wake callback.
  - A press on an enabled, active link
    with an app path and no press handler opens the URL through the engine.
    The router owns the resulting history and Back behavior.
  - A revision is acknowledged when its frame has been handed to the display, never before. While it waits, the engine keeps what changes and publishes it as one revision afterwards (`1231/acknowledged`).
  - A caller can stage into pixels retired by an earlier presentation. The painter resets every pixel to the display ground before drawing. Only a successful handoff releases the preceding frame's storage for reuse, so a refused frame leaves the displayed pixels and input targets intact.
  - Keys are aimed at the frame presented: a control the session has mounted and the display has not yet shown takes none (`1231/shown`).
  - Timers use the engine's deadlines: the host lends its clock, sleeps until the armed deadline, and posts the wake.
- **D3. The painter.**
  - One walk over the applied snapshot in paint order, holding no tree of its own (P12). It walks each node once (`1231/frame-work`).
  - A leaf with no scrolling port needs no child clip or paint order.
    Keep a scrolling port even when it has no children. Fit the padding
    edge only at a clip. For an opaque fill with four equal circular
    corners, the fitted radius is at most half the shorter side of the
    original box, rounded down. Clipping cannot shrink that radius.
    Compare the collected fills with software pixels at odd and even
    sizes (`seeded_projected_circles_fit_before_clipping_and_preserve_empty_scrollers`).
  - Borrow the children when their paint ranks are nondecreasing. A missing rank is zero. On an inversion, sort a copy stably so ties keep source order. Check the fill sequence with and without an inversion.
  - Text below the clip needs no line breaking. Wrapped text can overflow the box above the clip. Each extra line consumes at least one byte. Skip wrapping when even one line per byte plus the first line, at the scaled cell height, cannot reach the clip. Otherwise test each scaled line against the clip. If all 16 scaled columns of a glyph lie left of the clip, advance the pen without painting its dots. Stop looking up glyphs once the pen reaches the clip's right edge. Partially visible lines keep the same pixels as a full draw cropped to the clip.
  - For opaque text at scale one, a glyph cell that fits wholly inside a rectangular clip writes its ink bits directly. Compare the result with single-dot fills, including the fallback at clipped edges, rounded corners, and partial alpha.
  - Each edge of a box is moved to the nearest pixel boundary, so boxes that share an edge in layout share it on the display. A pixel is in a shape when its centre is. Nothing is antialiased.
    Round edges, corner radii and border widths to whole layout pixels,
    with ties away from zero. Form each edge in layout precision before
    widening to add the signed half pixel. The next smaller value than
    half a pixel must still round to zero
    (`seeded_pixel_snap_preserves_half_steps_and_saturates`).
  - Scan at most 128 columns to find a corner's inset. For a wider
    corner or a vertical radius above 65,535 pixels, solve the ellipse
    at the row centre with a 128-bit integer square root. Count odd
    half-pixel distances up to that reach. A small clip on a large box
    then costs bounded work per visible row and the products fit.
  - For opaque fills with four equal corners under a rectangular clip, fit the radii once. Each row has equal insets on both sides. Write the intersection of that span and the visible rectangle. The filled pixels must match those selected by inversion, including a clipped or oversized corner.
  - A presenter can collect opaque fills with equal circular corners under rectangular clips. Keep the fitted radius, unclipped box and visible edges in paint order. Cap the list at 65,536 and the longest box edge at 16,384 pixels so doubled distances fit the shader's integer arithmetic. At the first unsupported draw or exceeded bound, replay the prefix into the frame and finish there in the same walk. Input and scroll records are collected on either path.
  - A CPU presenter can select the dark values of authored colours and neutral
    roles. Check a covering panel's opacity in its active colour scheme.
    A translucent panel keeps the pixels and input targets beneath it
    (`seeded_dark_panel_keeps_ink_and_targets_visible_over_the_backdrop`).
    For a compositor backdrop, the presenter names a box in the current revision.
    Clear only the visible pixels of that box in paint order. Its children
    and later siblings blend over transparent black. Store premultiplied
    channels and preserve coverage through focus inversion and scaling.
    The ordinary display stays opaque. Compare a single walk against black
    and white grounds to within one level per channel, for both schemes
    (`seeded_backdrop_matches_two_opaque_mattes_for_text_and_translucent_layers`).
  - A window can pair its own measurer with a [native label painter](../host/linux/src/paint.rs).
    Hand it the inherited clip and ink at the label's place in paint order.
    A button title follows the border and precedes focus inversion. The
    [Windows reference](1197-the-windows-host-in-exact3.rfc.md) uses this
    path for both software and device frames. Project each logical edge to the
    nearest physical pixel, rounding ties up. Derive border widths from
    those edges. Keep controls and scrollports in layout units and map
    each input pixel to the last edge that rounded to it or earlier.
    Check every cell on both axes (`seeded_physical_clicks_hit_the_painted_cell`).
    The panel uses one physical pixel per layout unit.
    A CPU presenter can draw an inactive field through its label painter.
    Match its default fill and ink to the canvas. A bare field keeps the
    author's box when the presenter takes the label. Preserve the inset,
    clip, placeholder colour, typed spaces and password mask. Keep a focused
    field and its caret with the same editor.
  - A native painter can record each label at the number of fills that
    precede it. Keep the fills and labels together through expose. The
    Windows preview accepts up to 4,096 visible opaque labels with
    rectangular clips. The first unsupported draw replays both lists
    in order and finishes the frame on the CPU. At fractional scale a
    button inset can have unequal corners. Use one rectangle for the
    middle and a row per scanline at each end, up to 32 rows per end.
    Check the switch to keyboard focus after a scaled button
    (`seeded_native_text_stays_on_the_device_until_an_unsupported_draw`).
  - The hardware path can also collect opaque bitmap text under rectangular clips. Use the same glyph index, advance, line breaks, alignment and integer scale as the CPU. Keep the original cell origin and clip its 16 columns and full height. A space advances without a command. A glyph index must fit one byte. Keep the same edge and command limits as for fills. If a line exceeds either, remove its incomplete commands, replay the prefix and paint the entire line on the CPU. Check overflow at the last slot (`seeded_bitmap_batch_falls_back_in_the_middle_of_a_line`).
  - Draw an opaque button as its rounded outline filled with ink, the inset filled with the ground and its clipped caption. Keep keyboard focus inversion on the CPU. Check the same targets and pixels after a pointer press, Tab, Enter, expose and resize (`seeded_tally_labels_survive_keyboard_focus_and_a_new_count`). The panel, ordinary CPU frames and fill-only callers keep their existing text path.
  - After painting a single static hardware scrollport, verify that the ordered input targets match the direct children. When they do, record two limits on how far ink reaches above and below a row’s top. Require a flat list of controls in child order, without editors, nested scrollers or role-drawn faces. Only passive text leaves may occur below each row. Include wrapped text beyond its box. Require integral vertical geometry within the exact translation range.
  - On the same revision and surface size, shift every displayed target, including those outside the clip. Skip content only when the full vertical range misses the clip. A new revision, visible focus, open dialog, delegated drawing or sampled effect takes the full walk. Compare pixels, targets and selection with a full walk (`seeded_static_scroll_reuses_only_clipped_rows_and_keeps_every_target`, `seeded_static_scroll_preserves_overflow_and_falls_back_with_nested_boxes`).
  - A desktop frame can store a uniform ground as one opaque pixel. An opaque square-cornered fill covering the viewport replaces that word. Expand it to the full image before drawing a partial or blended fill. Reading a pixel, scaling and exporting the image give the same result as drawing into the full buffer.
  - A hardware presenter can supply the ground for a nonempty batch. In that case an empty pixel buffer represents the uniform ground. Pixel reads, export and scaling see that colour. A CPU write initializes the surface before drawing. An empty scene or a fallback draw produces a complete CPU image, including the prefix of accepted fills (`seeded_hardware_batch_uses_no_cpu_surface_and_falls_back_completely`).
  - An app can translate a node by whole pixels and replace the colour of its background for one presentation. Move the origin before snapping edges and clipping. Descendants, focus, scroll ports and input targets inherit the translated coordinates. The parent clip stays fixed. The scene and its layout remain unchanged. Compare against a scene laid out at the destination, including a clipped corner and a fill that sends the frame to the CPU.
  - The snapshot gives node membership. A plain, opaque box with no control or scroll flags needs no companion entry. An opacity-only change can create or retire that entry. Check both directions while keeping a named sibling and the matching revision (`seeded_plain_box_gains_and_loses_opacity_without_a_geometry_change`).
  - Walk the paint table alongside the current snapshot. Consume the next
    paint only when its key matches the visited node. Otherwise read by
    node number, including after clipping, a change of stacking order or
    a menu overlay. Start again for each frame. Resolve text ink where
    a label or descendant needs it. In a light scope with no color roles
    the stored light colors are final. Check skipped fills, reordered
    siblings and a dark subtree
    (`seeded_sparse_fills_follow_their_nodes_across_a_rank_change`).
  - The shared painter looks up passive row displacements by mounted node number (LLP 1197 D4). A presenter that accepts them may keep the companion while the group is active. Membership, controls and the metadata styles stay fixed. Advance the companion stamp with the scene and take fresh metadata on the first ordinary publication (LLP 1190 C9.2).
  - A box's background, border, corner radii, clip and stacking are painted as CSS defines them: elliptical corners fitted to the box (CSS Backgrounds 3, section 5.5), a border's inner edge from its widths (section 5.3), and a scroller's content clipped at its padding edge, rounded where the scroller is.
  - The check is against images from outside the scene: exact2's CPU painter's drawings of six pages (`painted/tests/pixels`). exact2 antialiases and this host does not, so the two must agree where exact2 drew a flat colour, and this host must draw a neighbouring flat colour where exact2 blended an edge (`1231/pixels`). Six seeded pages, each one thing different, are refused.
  - A control the scene leaves to its host (a button, a field, a progress bar) is drawn plainly, as a small display's interface draws its own: black ink on white, a one pixel frame. The control the keys are on is shown with ink and ground swapped.
  - An open dialog is painted above the page, centred, over a wash; the page behind takes no key.
- **D4. A keypad.**
  - A device with a D-pad and no keyboard to type on, such as a handheld or a remote control, sends its keys as a keyboard's. The app gives the host the device's table: each key code with the key it is, an arrow, Ok, Back, or another key by the name UI Events gives it. The Flipper One's table is in its first app (D7): the D-pad as the arrows, its centre as Enter, Back as Backspace, Esc as `Escape`, and the other four soft keys as the letters the interface sends, `x`, `c`, `v` and `b`. Those are keys a chord of `aria-keyshortcuts` may name, so a soft key's label is a button with that chord, and Contract needs no new form.
  - A key goes, in order, to: a shown button whose `aria-keyshortcuts` names it (a disabled one takes the key and presses nothing); the page's `keydown` handlers, at the focus and up, where `preventDefault()` keeps it; the keypad's default.
  - The defaults are LLP 1115.001.003's for a device with no pointer. An arrow moves the focus to the nearest stop that way, by the search copied from exact2 (`host/linux/src/remote.rs`), and scrolls it into view; with no stop that way, up and down scroll the page a line. Enter presses the focus. The checks are exact2's own cases (`1231/remote`), and a seeded search by nearest centre is refused.
  - A button whose `aria-keyshortcuts` names a key of the keypad is reached by that key and is no stop for the arrows: a soft key's label is not something the D-pad selects. A button whose chord the keypad cannot strike stays a stop.
  - A held key repeats at the compositor's rate. A repeat is not a press: an arrow keeps moving the focus, and a button, Enter, Back and Escape act once for one hold.
  - Back dismisses an open dialog, else goes back one entry, else asks the system, through the hook the app gave the host, to take the app to the background (D8). Where it does, the app keeps running there; otherwise the key reports that the app ends (`1231/leave`). Escape that nothing answers dismisses an open dialog and closes nothing, as on a keyboard (D10).
- **D5. Text.** One strike of one bitmap font, the public-domain font the panel's interface sets a selected row in, drawn at 16 CSS pixels with an 18 pixel line. Another font size is shown at the nearest whole multiple. The font is a BDF file compiled to a table at build (P18). One line breaker answers layout's measurement and breaks the painter's lines, so a measured line is the painted line.
  - Feed each line to measurement and painting with the same trimmed width. Carry each glyph advance once, including trailing spaces before the next word. When a word breaks the line, discard the separator and carry the word's own advance. Compare the text and width against measuring each candidate in full across all five whitespace modes and exact fits (`seeded_line_advance_keeps_spaces_and_exact_breaks`).
- **D6. The surface.** The frame goes to the compositor as shared memory (`wl_shm`, `xdg-shell`), two buffers in one pool. Each little-endian XRGB word already has the byte order the buffer needs. The write borrows the frame on little-endian hosts and converts the words on big-endian hosts. Only a released or unused buffer takes a write. The host draws when the compositor asks for a frame and not before, so an app whose output is slowed or hidden draws at that pace. A key is its Linux key code, whatever the keymap prints on it, since a keypad's table names those codes. A seat's devices come and go, and the host holds one object for each while the seat has it, so no key or press is heard twice. The binary links no C library but the system's.
  - Pair each Wayland proxy with the event type from its protocol module. The queue delivers events directly to the owning surface. Each handler keeps the user data type supplied when the proxy was created.
- **D7. The first app.** `apps/panel-monitor` is the panel's System Monitor: a menu and four pages, readings from `/proc` and `/sys` through one Rust function, a timer that reads them each second, two graphs of the last two minutes that the app draws as pictures (D9), and the soft keys' labels as buttons. Its plan is compiled at build, so the binary holds no Contract compiler. It also holds what the Flipper One gives an app beyond the display (`apps/panel-monitor/src/flipper.rs`): the panel's size, its keypad's table (D4), and the system interface's keyboard and background (D8), which it gives the host before showing the session.
- **D8. What arrives from outside a turn.**
  - An app function answers a call at once, or keeps the answer and gives it later from any thread. A function that waits for a device, a child process or the network does not hold the display: it draws and takes keys meanwhile. An answer dropped without being given fails its call (`1231/late-answer`).
  - On a keypad, Ok on a field puts the system's keyboard up for it, titled with the field's name and holding its text. What the person leaves in it is typed into the field; if they cancel, nothing is. The keys are the keyboard's meanwhile (`1231/keyboard`). The app gives the host the system's keyboard; with none, Ok on a field does nothing.
  - What arrives writes a byte to a pipe the loop waits on beside the display and the timer. The session's one settling pass delivers it, so nothing outside that pass runs the engine.
  - The app likewise gives the host what Back does when it has no step left. On the Flipper One the requests (the background, the keyboard) are HTTP's form over the socket in `FLIPCTL_SOCKET`, and live with the app, not the host (D7). An app started outside the interface has no socket: Back at its first screen ends it, and a field's keyboard is put away with nothing.
- **D9. Pictures.** A session boots with the links that admit images. An image reaches the host as a box and the name of its source, and the app gives the picture for a source: pixels as scene colours, drawn over the box with each of the box's pixels taking the picture's nearest, so a picture the size of its box is drawn pixel for pixel. An app that draws (a graph, a spectrum, a camera's frame) wakes the loop when it has a new picture; the session asks for it as it settles, and a source that gives nothing keeps its last (`1231/pictures`).

- **D10. A keyboard to type on.**
  - A session says which keys its display's keyboard is: a keyboard to type on, which is how it boots, or a keypad (D4). Both arrive as Linux key codes.
  - A keyboard's key is named by the US key map copied from exact2's Linux host (`host/linux/src/keymap.rs`), with Shift as held. The modifiers are tracked by their own key codes, each side apart, so the names do not depend on the compositor's keymap. The keys held as the keyboard arrives at the app count, and all are let go as it leaves.
  - A key goes, in order, to: a shown button whose `aria-keyshortcuts` names the chord with exactly the modifiers held; the page's `keydown` handlers; the key's default. A field keeps its typing: while the focus is in one, only Escape or a chord with Control or Meta is a button's. Enter and Space on a focused button are that button's and no other's chord.
  - The defaults are the web's. Tab moves the focus to the next stop in the page's order and Shift+Tab to the one before, around the ends, and scrolls it into view; a button with a key of its own is a stop here, as it is not for a keypad's arrows. A key that types joins the focused field's text at its end, and Backspace takes the last character. Enter and Space press the focused control, once for one hold. Escape dismisses an open dialog and otherwise does nothing: a window does not close on it. The Back key, and Alt with the left arrow, go one step back. The arrows scroll a line, Page Up and Page Down a port less a line, Home and End to the content's ends.
  - A field that takes each key as it is typed shows a caret at its text's end, and a text longer than the field is moved left to show it. On a keypad the system's keyboard types (D8), and a field shows none.
  - The focus is shown where a key put it. A focus a pointer or a finger placed is not shown until a key is struck, but on a field, which always shows it.
  - The checks are exact2's keyboard and shortcut cases (`1231/typing`). The same key codes on a keypad type nothing, which is the seeded case.
- **D11. A pointer and a finger.**
  - Both are aimed at the frame presented, as keys are (D2): the topmost control the frame shows at a point takes them, and behind an open dialog nothing does.
  - The pointer's button going down moves the focus to the control under it, or from everything when there is none; a disabled control leaves the focus where it is. The control is pressed when the button comes up still on it. Moving focus by pointer or touch requests a frame only if it changes the visible focus ring or caret. Other pending frame requests stand.
  - A finger is a tap while it stays within the slop of where it came down, 8 pixels, which is Android's. A tap focuses and presses at its lift, and a drift that leaves the control inside the slop is still that control's tap. Past the slop the finger pans: the innermost scroller under where it came down that can move that way follows the finger from there, and the lift presses nothing.
  - The wheel moves the innermost scroller under the pointer that can move that way, so a scroller at its end hands the turn to the one around it.
  - When one scrollport is under the pointer, a host can sample consecutive wheel turns at that point in one direction. Apply each delta to the preceding offset with the port’s bounds and report the final position once per sample (LLP 1172.002 E7). A stationary turn or an edge ends the sample. For overlapping ports take one turn at a time so a new frame can retarget the wheel. Check the handoff with `seeded_nested_wheel_retargets_each_turn_at_the_inner_limit`.
  - With a keypad a press on a field puts the system's keyboard up (D8); with a keyboard to type on, it only takes the focus.
  - The checks are exact2's touch cases (`1231/pointer`). A slop of none is the seeded case: a drifting tap then presses nothing.
- **D12. A denser display.** The session is laid out and painted in the surface's own pixels. Where the compositor prefers more buffer pixels to each (`wl_surface.preferred_buffer_scale`), the frame is given with each pixel repeated as a square of that side, so an edge stays hard (`1231/scale`). The pointer's image is asked of the compositor by name (`cursor-shape-v1`).

## 3. What does not hold yet

Each is a limit of this slice, stated so that no reader assumes otherwise.

- **Run on a device.** The host has not run on a Flipper One, nor under its system interface.
- **The surface has no check in the gate.** `wayland.rs` is compiled on Linux only. It is type-checked for Linux and has been run by hand under a headless compositor, with keys pressed by Linux key code through a virtual keyboard, the pointer moved and pressed through a virtual pointer, and the output set to twice the density; no unit runs it. A finger has not been run on a display: that compositor has no virtual touch device.
- **Pictures from files.** The host decodes no image file: an app gives each picture as pixels. An SVG is laid out and not drawn, and a canvas node is laid out and not drawn.
- **Paint.** `overflow="hidden"` on a box that does not scroll publishes no clip, and a dashed border is drawn solid: `pixels.rs` lists both pages as awaited, and each must differ until it is fixed. Opacity multiplies each paint's alpha, which is group opacity only where nothing in the group overlaps. Of nested rounded clips only the nearest rounds.
- **A desktop's look.** The painter draws a control plainly, as a small greyscale display's interface does, and draws text in one bitmap font with no antialiasing. A desktop's controls, the system's fonts and antialiased text are not built. A window draws no decorations of its own and asks the compositor for none, so a compositor that leaves them to the app shows the window with no title bar.
- **Text.** One font and one weight, ASCII only. A field's Return is not sent: text typed reaches the page's `input` handler and no `submit`.
- **Typing.** A keyboard is read as a US keyboard whatever keymap the compositor holds, and there is no input method. A field is typed at its end: the caret does not move, and there is no selection and no clipboard. A `keydown` handler is given the key's name and not the modifiers held.
- **Streams.** A stream is a call answered when there is more, which the page asks again. The answer can now come later; no app here streams yet.
- **Input.** No horizontal scrolling. Tab and the D-pad skip a negative `tabindex` while allowing explicit focus. A box can opt in with `tabindex=0`. Tab follows page order even for a positive index. A key's release reaches no page: the engine has a door for `keydown` and none for `keyup`. A `keydown` handler cannot tell a repeat from a press.
- **Pointer and touch.** Only the pointer's first button is read, and nothing is told that the pointer is over it. One finger is followed, and a scroller stops where the finger lifts. A control is hit by its box: a box that takes no input does not shield a control painted under it. Where the compositor lacks `cursor-shape-v1` the pointer keeps the image it came with.
- **Density.** A display is served at a whole multiple; a fraction is left to the compositor to scale.
- **Controls the engine does not size.** A checkbox, radio, switch, select or range is refused by the engine's admission in every configuration. A page says the panel's own settings rows with a button and its `keydown` handler, which `session.rs` holds (`a_settings_row_changes_its_value_with_left_and_right`).
- **Building.** A session boots with links that admit any plan, which links the evaluator and the style parser. A product's own links, an HTTP carrier, and packaging as the interface's app bundle are not built.
- **Work law (W10).** `1231/frame-work` counts the walk at three sizes; no seeded walk that does more is kept.

## 4. Open questions

1. **A metric column for the panel.** The `Neutral` column sizes an unstyled button at 34 pixels, a quarter of the panel. The panel's own rows are 20. *Recommendation:* a column for the panel in the metrics table, before more controls are drawn. *Confidence:* 70.
2. **The other faces.** The panel's interface sets a row at rest and its titles in two more fonts, one of which is share-alike. *Recommendation:* carry the permissively licensed one beside its notice; leave the share-alike face to an app that accepts its terms. *Confidence:* 60.
3. **Where the engine's driver lives.** This host and the terminal host each hold the loop that settles a session. *Recommendation:* move it to one crate both link, once a second painted host needs it. *Confidence:* 65.

## 5. Linux desktop alpha

LLP 1231.000 governs the installed desktop hosts, the CLI and durable
local resources. The trial below remains an independent comparison.

The runner lane targets Ubuntu 24.04 x86-64 with the unmodified Notes app
in `apps/notes/app.contract`. The GTK 4 trial in `host/linux/trials/gtk`
uses the app's sample data to exercise the list, detail route, editor, save
and refreshed list in one session. Its in-memory HTTP handler answers only
`notes.example`. Relaunch restores the two original notes.

The worker opens a compiled plan or compiles the form fixture. At each leaf
the painter can hand its face and final rectangle to a toolkit. The worker sends
the painted ground and the native leaves together and acknowledges that frame
after the window's frame clock signals `after-paint`. GTK keeps each surviving
entry by node id. An edit has a serial so that a publication answering an earlier
edit cannot overwrite later typing. GTK applies a changed value from the app
without sending it back as a new edit. The Back button and Alt+Left post the
same Back event to the router. The window keeps no history.

The window measures an entry and a button at startup. Auto-sized rows allow
at least the taller control's minimum height. A plain button with one text
child becomes a single unframed GTK button. Its child supplies the label.
The panel still uses the bitmap font's line height.

### Running the trial

Use the pinned Rust toolchain with a C compiler, pkg-config and GTK 4 development
files (`build-essential pkg-config libgtk-4-dev` on Ubuntu). From the checkout run

```sh
cargo build --locked -p exact-linux --features gtk4 --examples
cargo run --locked -p contract --bin contract -- build apps/notes/app.contract --target linux -o target/debug/examples/notes.plan
target/debug/examples/gtk-notes
```

For a relocatable trial build, run
`cargo build --locked --release -p exact-linux --features gtk4 --example gtk-notes`.
Copy `target/release/examples/gtk-notes` and the compiled `notes.plan` into
one directory. Run `gtk-notes` there on a Linux desktop with GTK 4.
The program reads the plan beside its executable. It needs neither Rust nor
the source tree.

With Xvfb, xauth, xdotool, D-Bus, AT-SPI, python3-pyatspi and python3-xlib,
run both windows through the external reader

```sh
xvfb-run -a dbus-run-session -- /usr/bin/python3 host/linux/trials/gtk/desktop_test.py target/debug/examples/gtk-desktop target/debug/examples/gtk-notes
```

The test reads the form through AT-SPI, edits and pastes in the field, saves
by keyboard and pointer, reads the changed ground pixel on the display, checks
the wider field after resize and closes the window. In Notes it checks that
the two rows do not overlap, edits Ideas, saves, goes back, reopens the row
and reads the saved title. The panel tests check that delegating faces
preserves hit targets and leaves no duplicate ink.

### Proposed alpha release criteria

For alpha, require the same journey from a distributed build on a clean Ubuntu
machine without Rust. Verify keyboard and pointer input, clipboard, input
method composition, resize, focus and AT-SPI on Wayland and X11. A second
machine should repeat the run when available. Record the display backend,
scale and GPU with each result. Keep the release open until an author can
build and run through the versioned toolchain and the app can save across
relaunch using its real data path.

The trial retains bitmap text widths and draws themed controls above the CPU
surface. Clipping, stacking, authored typography, scrolling, dialogs, fractional
scale and frame cost remain unqualified. The renderer decision stays with
LLP 1185.003 E1. Production code follows LLP 1177.010 §3.
