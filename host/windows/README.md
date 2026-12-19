# Windows desktop preview

The Win32 host runs a compiled Contract plan in one resizable window. It uses
the shared engine and defaults to the CPU painter. The Windows x64 developer toolchain and this
app host have separate release criteria.

For remote checks, [reuse one SSH connection](../../llp/1197.001-reusing-ssh-for-windows-tests.research.md)
for the build, tests and file transfers. Wait on Windows. Interactive
tests need the signed-in desktop and run one at a time. Record
[private desktop and foreground results separately](../../llp/1197-the-windows-host-in-exact3.rfc.md#d7-native-windows-msvc-ci-by-capability-class-and-m3-platform-order).

## Open a form and a routed app with one executable

Build the private preview with `apps` to open both kinds of plan.
Use a fresh build of each plan from this checkout.

```powershell
cargo run -p contract --bin contract -- build host/windows/form/letter.contract --target windows -o target/Letter.plan
cargo run -p contract --bin contract -- build host/windows/tests/reading-list.contract --target windows -o target/Reading.plan
cargo run -p contract --bin contract -- build host/windows/form/journal.contract --target windows -o target/Journal.plan
cargo run -p contract --bin contract -- build host/windows/form/packing.contract --target windows -o target/Packing.plan
cargo build --release -p exact-windows-form --features apps,exact-windows/directwrite
.\target\release\exact-windows-form.exe .\target\Letter.plan
.\target\release\exact-windows-form.exe .\target\Reading.plan /read/navigation
.\target\release\exact-windows-form.exe .\target\Journal.plan /stop/Bay
.\target\release\exact-windows-form.exe .\target\Packing.plan
```

Edit Subject and check the draft heading. Close that window and open
the reading list at **Navigate by keyboard**. Choose **Bookmark** and
return to the list. The app keeps each session in memory. With no
arguments the same executable opens Profile.

[Trip Journal](form/journal.contract) opens at **Bay**. Type a few words
in **Notes for the whole trip**. In **Next stop**, enter **Lake** and
press Enter. Try another stop with **Visit**. Press Alt+Left or Browser
Back to retrace the trip. Only the heading changes. The two fields keep
their text, selection and undo history.

In [Packing List](form/packing.contract), type a destination and press
Enter. Tab to **Reminder**, replace **Bring water** with **Bring tea**
and press Enter again. Focus moves to **Show reminder**. Press Enter to
reopen it. The reminder keeps your text and starts a new undo history.
The destination and packing list keep their existing undo histories.

Add `exact-windows/quads` to the feature list to try hardware D3D11
for the reading list. Forms keep their native fields and DirectWrite
layouts. A form without routes accepts only the root URL. A plan with any
field, including an inactive one, must meet the [form requirements](#open-a-compiled-form).
The preview shows an error if it cannot open a plan.

In a signed-in Windows session, [check the launcher](form/tests/desktop/runner.rs)
alone on a private desktop. The test edits fields through UI Automation
from another process and checks the heading after Back. It sends no
system input.

```powershell
cargo test -p exact-windows-form --features apps,exact-windows/directwrite --test mixed runner::seeded_launch -- --ignored
```

## Run the tally

From the repository root on Windows with the pinned Rust toolchain and MSVC,
run these commands in PowerShell.

```powershell
cargo run -p contract --bin contract -- build host/windows/tests/tally.contract --target windows -o target/tally.plan
cargo run -p exact-windows -- target/tally.plan
```

Click **Admit** once. The total should change to 1. Press **Tab** and **Enter**
to reset it. Resize the window or move it between displays. The controls should
still respond where they appear. To run Hello, replace the source path with
`apps/hello/app.contract` and use `target/hello.plan` in both commands.

## Try native labels and button titles

Build the multilingual sample on Windows. The `directwrite` feature selects
the reference renderer for the command-line runner.

```powershell
cargo run -p contract --bin contract -- build host/windows/tests/labels.contract --target windows -o target/labels.plan
cargo run -p exact-windows --features directwrite -- target/labels.plan
cargo test -p exact-windows --features directwrite --test labels
```

Look for a color globe and a heading in French, Greek and Hebrew. Narrow the
window until the heading wraps. Click the Arabic button below the paragraph.
Its title should change to **Bonjour** and the greeting below it to Arabic.

This preview uses Segoe UI and Windows font fallback for plain paragraphs
and single-line button titles. To draw them on a D3D11 adapter, run

```powershell
cargo run -p exact-windows --features directwrite,quads -- target/labels.plan
cargo test -p exact-windows --features directwrite,quads --test shaders -- --include-ignored
```

The second command needs a signed-in desktop. It reads the result on both
hardware and WARP and resizes an offscreen composition buffer. The app
uses the same layout in both paths. Press Tab to move focus to the button.
The focus outline switches the frame to the software painter.

Move the window to a display with a different scale.
Text and buttons should redraw at the new resolution. A change of scale
alone should preserve the line breaks at the same logical window size.
The display-only build defaults to the bitmap font. Use the [combined preview](#open-a-form-and-a-routed-app-with-one-executable) to edit text.

## Compare Windows presentation on the tally

Build `target/tally.plan` as above. Run each command on the same Windows
desktop, closing the previous window first.

```powershell
cargo run --release -p exact-windows -- target/tally.plan
cargo run --release -p exact-windows --features warp -- target/tally.plan
cargo run --release -p exact-windows --features quads -- target/tally.plan
```

The first run uses GDI. The second sends the same pixels to DirectComposition
on the WARP software adapter. The third requests hardware D3D11. It draws the
tally’s opaque backgrounds, button faces and bitmap labels in one draw.
Press **Tab** to show keyboard focus. The inverted control needs a CPU
frame. Click **Admit** to return to hardware drawing. Translucent text
and text under a rounded clip also use a CPU frame.

Check the commands and compare the shader output with the CPU image.
The last command needs a hardware D3D11 adapter. The readback checks
use offscreen textures and leave the desktop alone.

```powershell
cargo test -p exact-windows --test quads
cargo test -p exact-windows --features quads --test shaders
cargo test -p exact-windows --features quads --test shaders -- --ignored --exact seeded_labels_match_hardware_readback --nocapture
```

Repeat the pointer and keyboard steps at each scale. Resize, minimize
and restore the window. Watch for uncovered edges, stale frames or shifted
controls. These options apply to the general runner. The Profile form keeps
its native child windows and its own drawing path.

## Try the reading list

```powershell
cargo run -p contract --bin contract -- build host/windows/tests/reading-list.contract --target windows -o target/reading-list.plan
cargo run -p exact-windows -- target/reading-list.plan /read/navigation
```

Select **Bookmark**, then **Back to reading list**. The saved article is
marked in the list. You can save one article at a time. Closing the window
clears the bookmark. The articles are compiled into the plan.

## Try the Profile form

Run the [Profile preview](form/app.contract) on Windows with MSVC.

```powershell
cargo run --release -p exact-windows-form
```

Use synthetic data. Enter a display name and press **Tab**. Type a made-up
code and press **Tab** again to write a note. The code field draws one
bullet per grapheme. The panel below shows your name and whether the code
and note have content. Closing the window discards all three values.

The name allows 48 UTF-16 units and the code allows 64. For example, 🦊
uses two units and draws one bullet in the code field. If a paste would
exceed the limit, the entire selection stays intact. Notes has no authored
length limit.

If an edit joins two emoji into one character, the caret follows the
joined character. **Backspace** removes it in one step. In the code
field the joined character occupies one bullet.

The fields accept [whole Unicode characters](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-unichar)
from Windows input tools. Hold a key near the length limit. If Windows
sends several repeats in one message, the field inserts as many complete
characters as fit in a single edit. An emoji that needs two UTF-16 units
leaves a one-unit selection intact when the field is full.

In an ordinary field, queued characters can share a redraw, including
repeats from a held key. The window sends each edit separately and
checks for a ready frame after each message. It collects up to 32 UTF-16
units or 4 ms of input for the same field. A repeat that would cross
the limit starts the next redraw. A larger repeat gets a redraw of its
own. The window never waits for more typing. Private input stays separate.

When you type at the end of Notes, Windows text services can receive
one change for the characters in that redraw. Each character message
still reaches the app separately. Replacing a selection, typing in the
middle of a note and composing with an IME keep individual notifications.

In Notes, press **Enter** to start a paragraph. The text wraps as you
resize the window. Use **Home** and **End** to move within a visual line.
Hold **Ctrl** to reach the start or end of the note. Use **Ctrl+Up** and
**Ctrl+Down** to move between paragraph starts. **Page Up** and **Page
Down** move by a screen with one row of overlap. Hold **Shift** with
any movement key to select. The mouse wheel scrolls without moving the
caret. To select more than a screen of text, drag above or below Notes
and hold the mouse button. Bring the pointer back into the field to stop
scrolling, or release to finish the selection. **Shift+Tab** returns to
the code.

Single-line inputs scroll horizontally when the caret reaches the edge.
Moving the caret within the visible text keeps that text in place.
Resize the window while editing a long line. The field keeps the text
in place until it needs to reveal the caret or fill a gap on the right.
To extend a selection, hold the mouse button and drag past the left
or right edge. Move back inside or release the button to stop scrolling.

Try a long paragraph of color emoji in Notes. Scroll, select across
a wrap and type at the end. Windows still lays out the entire paragraph.
The editor can skip [drawing offscreen runs](editor/src/tsf/line/visible.rs)
in a paragraph taller than the field or a single line scrolled
by more than the field width. Try alternating letters and emoji in
Note, then select back across the left edge. Marks that reach the
field should stay visible.

In a wrapped paragraph with color emoji, the editor can keep pixels
above and beside an edit. Type after Hebrew and English text on the
same line until the text wraps and the field scrolls up. The editor
can move unchanged rows in either direction. Delete the last word.
Scroll up two rows and back down. Check the top and bottom edges for
missing or duplicated text, especially the skin tones of emoji.
Make the field tall enough for ten rows. When a deletion brings
back a row at the top, the editor can keep the rows between that
edge and the last word. Try resizing and changing scale. On Windows
builds without the color drawing API, the editor uses the full layout.

In Notes, repeat `👍👍🏾👍🏻❤️🎶🤝` until the text wraps. Place the caret after
the first thumb, type Z and resize the field. Check that the other
thumbs keep their skin tones and the heart stays beside the musical
notes. The [redraw tests](form/tests/desktop/device.rs) compare the
caret, selection bounds and every pixel at four scales.

In Notes, try a long Japanese or Khmer paragraph. Type in the
middle, resize the window and undo. Check that the original characters
and caret return. While measuring a paragraph, the editor can
[reuse a font choice](editor/src/tsf/fallback.rs) when Windows asks
the same question again. It drops the answers after measurement.

Paste a list of stations with zero-width spaces between numbers and
names. Type in the middle of a name, select across a line break and
undo. Repeat with halfwidth katakana, or with a mix of English and
Ethiopic labels. A zero-width space can affect wrapping. Check that
the caret stays beside the letters you enter.

Try 55 copies of `불🔥떡🍡호랑이🐯콩🌱` in Notes. Press **Ctrl+End** and
type W, then X. Check that both letters appear after the last sprout.
From 512 UTF-16 units, the editor can shorten [font searches](editor/src/tsf/fallback.rs)
in paragraphs with many emoji while keeping layout on the window thread.

Ordinary fields lay out a paragraph in the background from 4,096
UTF-16 units. This can start at 1,024 units when Han characters
or emoji fill most of the paragraph or ASCII letters or digits often
alternate with Han or Hangul. Even shorter paragraphs use the worker
when 256 UTF-16 units come from [scripts that can take longer to
measure](editor/src/tsf/fallback.rs), including Sinhala, Tibetan,
Mongolian, Nko, Mandaic, Adlam, Gurung Khema and Miao. One Adlam
letter counts for two units. Try 128 copies of `ߞߊ߲ `, 80 copies of
`བོད་ཡིག་ ` or a few hundred copies of `City ࡌࡀࡍࡃࡀ `,
`A 東京駅 B 新宿駅 C 品川駅 `, `第1区 第2区 第3区 第4区 ` or
`1호선 2호선 3호선 4호선 `. Type two letters at the end, select
across languages and check the selection after delete and undo.
When you type again, the editor can drop the earlier draft as it
prepares the text for Windows. For paragraphs that reuse font choices
or shorten searches, it can also stop at the next font lookup.
It measures the entire updated paragraph before showing it.

Paste a few hundred copies of
👍👍🏾👍🏻❤️🎶🤝 into Notes and immediately type two letters.
Check that both letters appear in order and the skin tones stay intact.
Repeat with 🇺🇦❤️🇬🇧❤️ and ✈️❤️☝🏻☘️. Check flags and colors after undo and redo.
The previous text stays on screen and the caret hides until layout is ready.
A long paragraph just outside Notes can wait. Typing in the short
lines beside it keeps the caret visible. Try a long paragraph ending
in W followed by enough short lines to fill Notes. At the start of
the first short line, press Left and immediately type X. The field
can insert X after W before Windows measures the long paragraph.
Press Ctrl+Z to remove X.

Try two long paragraphs in Notes. Type at the start of the second
while the first is still wrapping. The editor can [reuse the first
layout](editor/src/tsf/prepare.rs) across several keystrokes. Narrow
the window and check that both paragraphs wrap to the new width.

When a key needs the positions of wrapped lines, the field queues
the key and following text while Windows measures the paragraph.
The caret hides until the field paints. A drag can pause for layout.

In a single-line input an arrow can move between simple letters in
the same direction while layout runs. It can also cross numbers,
spaces and punctuation within left-to-right text. Try pasting a long
line ending in “Hello!”, then press Left and type immediately. The new
text goes before the exclamation point.

In Notes, paste a long paragraph ending in “draft”. Press Ctrl+Left
and then Right. Hold Shift and press Left to select the d. Type X and
check for “Xraft”. With “שלום” at the end, use Ctrl+Left,
Left and Shift+Right to select the first letter. Undo after typing
should restore the word in either case.

Try the same steps with “école”. Here the e and its accent are
separate characters. Right moves over both. Shift+Left selects both.
Typing X should give “Xcole”. Undo should restore the letter with
its accent. Try the first letter of “סֵפֶר” or “كُتب” with Left
and Shift+Right. Check that replacing or restoring the letter also
replaces or restores its vowel mark.

Repeat with a separate first paragraph containing a direction
override. The edit can still go through while the word wraps.
If the override is in the same paragraph as the word, the arrows
wait for Windows to place the letters.

An isolate keeps a passage from changing the direction of the text
around it. For example, a pasted price can carry an isolate in a
paragraph that mixes Hebrew and English. You can still step into
the first letter of a word and select it as above while Windows
wraps the paragraph. Moving past punctuation or collapsing a
selection can require the new layout.

In Notes, paste a long paragraph starting with a word in English.
Press Ctrl+A, then Right and type X. The field can append X while
the paragraph is still wrapping. Undo and try Left instead. X should
appear at the start. If both ends read right to left, the arrow
waits for Windows to order the selection on screen.

In Notes, paste a long paragraph ending in `Done.`, press Left and
immediately type X. The note should end in `DoneX.`. Press Ctrl+Z to
restore the sentence. Repeat with `v2.0`, `(end)` and `東京。`. Look for
`v2.X0`, `(endX)` and `東京X。`.

Try the same edit after a long paste ending in `Hello 🦊`, `Call 👩‍🚒`
or `Flag 🇬🇧`. Left steps over the whole emoji. Typing X should give
`Hello X🦊`, `Call X👩‍🚒` or `Flag X🇬🇧`. Shift+Left selects the whole
emoji for replacement, even if it spans two visual rows.

At a paragraph boundary, Left from the end or Right from the start
can move one character into left-to-right text while the lines wrap.
This includes simple Latin, Greek, Cyrillic, Han and kana letters,
nonspacing accents on those letters, spaces, common emoji, digits
and punctuation. A bracket beside right-to-left text or a possible
soft wrap can make the next character wait for the new position.
A click, shortcut or focus change can pause briefly to finish that
input. If a text service moves the selection first, the field beeps
and cancels the waiting keys.

In Notes, paste a long English paragraph. Immediately press Up, Home
and Delete. The first character on the previous visual line disappears.
Try Backspace, Ctrl+Delete, Ctrl+Backspace or Enter in place of Delete.
These keys keep their order while Windows wraps the paragraph. Tab
finishes the edits before moving focus.

In a note with several screens of emoji, press **Ctrl+End**. Type W,
press Backspace and repeat with X. Both times the last line and caret
should return to their original positions. The editor can restore a
saved drawing of the paragraph when the text matches.

Place the caret at the end of a long note. Make the window taller,
type until a word wraps and press Backspace to remove what you typed.
Shorten the window again. The caret and the last word should stay
visible. Scroll up until the caret leaves the field, then shorten the
window again. The top line should stay in place even if part of it
is out of view.

Moving the window keeps a scrolled note in place. Try scrolling far
enough to hide the caret, then resize the window or change the text
size in Windows. The passage at the top should stay in view. Type a
letter to return to the insertion point. Press **Ctrl+Z** to undo.

Scroll quickly while resizing a long note. Try a long run in one
direction, then several quick reversals. The window should respond
while the text wraps. Each turn counts, even across several screens.
At the top, scroll up and then down. The first downward turn should
move the text. Click a word while the text wraps, type a letter and
undo. Check that the caret returns to the word you clicked.

In Notes, separate two long paragraphs by several screens of short
lines. Jump between them with **Ctrl+Home** and **Ctrl+End**. Try
this with two copies of the same paragraph. The editor can reuse
the layout and place the caret in the right copy. Type a letter at
the end, jump to the start and undo. The caret should return to the end.

Each ordinary field can keep two extra views within a shared limit
of 64 paragraphs and 131,072 UTF-16 units. Undo and redo take priority,
followed by restoring the window size. A new width, scale or font
can require a new layout.

All three fields use the system caret width and blink settings.
The field draws the new text before moving the system caret. If the
copy fails, the field clears the caret. Try typing while switching focus
or resizing the window. Check that the caret stays with the focused text.

The fields support clicking, dragging, **Shift** with the arrows and **Ctrl+A**.
**Left** and **Right** follow the visible text through Hebrew and Arabic
runs. Use **Ctrl+Left** or **Ctrl+Right** to move by word.
Hold **Shift** as well to select. Double-click a word and keep the second
click held to drag by whole words. Drag back across the starting word to
select in the other direction. **Ctrl+Backspace** and **Ctrl+Delete** remove
text up to the previous or next word boundary. These commands treat the
code as a single unit.

In Notes, paste two words separated by a tab. Put the caret just after
the tab and press **Ctrl+Backspace**. Both words should remain. Undo,
then press **Ctrl+Shift+Left** to select just the tab. Try two tabs in
a row. Each takes one step. A run of thin spaces takes a single step.

Hold **Backspace** or **Delete** across a line break or a sequence
of joined emoji. When Windows sends several presses at once, the
first removes any selection. The rest remove whole characters, or
words with **Ctrl**. In Notes, undo once to restore the deleted text.

Selected text uses the Windows highlight colors. Color emoji keep their
original colors inside the selection.

To try larger text, select a few words in **Notes** and change **Text
size** in Windows accessibility settings. Check that the lines wrap
earlier and the same words stay selected. Return to the original size
and undo your edit. The preview scales field text, hints and password
bullets. Give a single-line field a minimum height in `rem` so it can
grow with the text. A fixed box limits growth to keep one line visible.

All six form examples enlarge their labels with the editors. In
**Profile**, **Private demo code** moves below **Display name** when
the fields no longer fit side by side. Tab into the code field to
bring it into view. In **Letter**, a long subject stays on one line
in the preview. The editor keeps the full draft.

Use `white-space="pre-wrap"` with `flex-shrink=0` and a minimum
height for paragraphs that need more lines. Use `rem` for the font
size and allow the page to scroll. Labels with a fixed font size
keep their original size. Native buttons use the system font and
limit enlargement to the available space.

The form preview follows [Windows contrast themes](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes).
The page, field backgrounds, text, hints and borders use the window
and window text colors. A double border identifies the focused field.
To check a live switch, select part of a note, change contrast themes
and return to the field. Check that the draft and selection survive.
This support covers forms. The general display still needs separate
contrast work.

In the name and notes fields, use **Ctrl+Z** to undo and **Ctrl+Y** or
**Ctrl+Shift+Z** to redo. Consecutive typing and repeated deletions in one
direction form groups. A committed IME conversion is one change.

Right-click in a field or press **Shift+F10** or the **Menu** key. A
right-click on selected text keeps the selection. A click elsewhere
places the caret there. Select **Delete** to remove the selection.
The private code menu offers only Paste, Delete and Select All. Changing
focus or the selection while the menu is open cancels the command.

In **Letter**, type `speling` in **Message** with a US English keyboard
and dictionary. Select the word, press **Shift+F10** and choose
**spelling**. **Ctrl+Z** restores the original word. The preview asks
Windows for suggestions when you open the menu on one selected word.
Set `spellcheck=true` to enable this in an editable text field.
Read-only fields and passwords always skip the lookup.

If the active input method supports reconversion of the exact
selection, the menu also offers **Reconvert**. To try it with the
Microsoft Japanese IME in hiragana mode, select just `カ` in `Z🦊カ🦉`.
Press **Shift+F10**, choose **Reconvert**, press **F6** and then
**Enter**. Look for `Z🦊か🦉`. **Ctrl+Z** restores the selected `カ`.

Use **Ctrl+C**, **Ctrl+X** and **Ctrl+V** for plain text. Windows line
endings become line breaks in Notes. The other fields strip line breaks
on paste. The private code allows paste and suppresses copy, cut and
history. Text you copy from the ordinary fields goes to the system
clipboard and can outlive the app. Copy and Cut allow up to 16 MiB
of Windows text, including both units of each line break and the final
zero. If the selection is too large, Cut leaves the draft and previous
clipboard contents intact.

The private trial uses Windows text services for the name and notes and
DirectWrite for all three fields and the form labels. Enter an emoji
in Display name and compare it with the summary. The summary stays
on one line and shows an ellipsis when the name is too long.

Through UI Automation, a client can
read or replace Display name and the draft's Subject, then follow changes
through the Value property. A read preserves focus. Replacing text moves
focus to that field. The private code denies both operations.

In any ordinary field, a client can read text, find a phrase, select it
and track the selection through edits and Undo. Ask for the visible
text or scroll a range into view without moving the caret. In the
reservation at 225% text size, focus **Review** and ask UI Automation
to show the email range. The page should reveal the email field
while focus stays on **Review**. Check that `IsOffscreen` changes
to false when the field appears. It should stay false while any part
of the field is visible, including just the border.

In a long draft, put **🦊Oak** near the start and **🦊OAK** near the
end. Ask UI Automation for **🦊oak** with case ignored. Check that
forward search returns the first spelling and backward search returns
the second. Replace the first match and search again. Both directions
should now find the second match. Undo should restore both spellings.

On a wrapped line, compare the text from the caret to the start of the line with
the selection after **Shift+Home**. Outside the paragraphs DirectWrite
has laid out, line navigation follows paragraph breaks. The private
code offers no text ranges. Narrator qualification remains open.

## Open a compiled form

Build the [draft](form/letter.contract) and open the plan with the same
executable. Use plans you build from this revision.

```powershell
cargo run -p contract --bin contract -- build host/windows/form/letter.contract --target windows -o target/Letter.plan
cargo run --release -p exact-windows-form -- target/Letter.plan
```

Clear **Subject** to see “Add a subject” in the field. The heading
stays empty until you type. Press **Tab** and clear **Message**.
The field shows “Write a message” and the status reads “Empty message”.
**Ctrl+Z** restores the draft. Closing the window discards the edits.
Launching without an argument opens Profile.

Give an input or textarea a constant `placeholder` and a separate
`aria-label`. The [draft](form/letter.contract) uses `::placeholder`
to set the color of the subject hint. UI Automation exposes the hint
as `HelpText`. A cleared field still has an empty document.

Build [Pickup](form/pickup.contract) the same way. Tab to **Pickup code**,
press **Ctrl+A** and **Ctrl+C**, then tab through **Directions** to
**Your note** and press **Ctrl+V**. The note should read `FERN-204`.
You can select and copy the code and directions. Typing, cutting
and pasting leave both fields unchanged.

To try the [reservation](form/contact.contract), build it with the
same command using `host/windows/form/contact.contract` as the source
and `target/Contact.plan` as the output. Open the plan and tab through
the four fields. On a touch device, compare the keyboards Windows
offers for an email address, phone number, guest count and budget.
Type **4** into **Guests** and press **Enter**. The heading changes to
“Reviewing party of 4”. Type **5** without submitting. The live party
size below now reads 45 and the heading still shows 4. Press **Ctrl+Z**
to return to 4. Type **2** and click **Review**. The heading now shows
42. To review from the keyboard, tab from **Guests** through **Budget
per guest** to **Review** and press **Space** or **Enter**.

Try the smallest window with **Text size** at 225%. **Guests** and
**Budget per guest** stack. Tab through **Review** and back with
**Shift+Tab**. The page scrolls to keep the focused control in view.
Use the wheel, the vertical scrollbar or **Page Up** and **Page Down**
to move the page without moving focus. Scroll **Email address** out
of sight while it has focus. Type a letter to bring it back. Repeat
with **Left Arrow** and **Ctrl+Z**. A multiline field handles its own
scrolling. Restore your original text size when done.

The `submit` handler on a single-line input and the `press` handler
on a button can use the same action. Give the button a short,
constant caption and room for the system font. Windows draws it
and uses the caption as its accessible name.

```contract
button "Review" press=review width="6rem" height="1.875rem"
```

Use actions without arguments. They can read all the fields and
update other local state. Only a field’s own `input` action can write
its value. Enter during composition belongs to the input method. Enter
in a textarea starts a new line.

Set a constant `inputmode` on a plain input or textarea to suggest a
keyboard. Use `text`, `numeric`, `decimal`, `email`, `tel`, `url` or `search`.
The hint leaves typing and paste unrestricted. The preview rejects
`none` because it cannot suppress the touch keyboard.

For your own form, use views, text labels, plain
text fields and buttons. Give each editable input or textarea its own
string state and one input action that assigns the incoming value to
that state. For a read-only field, give `value` a string literal or its
own string state, set `readonly=true` and omit the input and submit
actions. Use a textarea for a value with line breaks. The host checks
initial values even in hidden branches. Labels can show expressions.
Keep styles and field settings constant. Leave
room for every control at the smallest window size, 420 × 446 logical
pixels. A layout that clips or overlaps controls will close with an error.
With `apps`, a submit or press action can navigate. Use `if` and `else`
to show fields and buttons as the route or a draft changes. Use a
distinct string state for each field, even in mutually exclusive branches.
The form preview rejects repeated rows, styled or disabled buttons,
other controls, services and password fields in supplied plans.

## Edit Markdown source

In a copy of [Letter](form/letter.contract), add `markup="markdown"` to
the editable `textarea`. Leave the value and input action in place.
Save the copy as `target/Markdown.contract`.

```powershell
cargo run -p contract --bin contract -- build target/Markdown.contract --target windows -o target/Markdown.plan
cargo run -p exact-windows-form --features apps,markdown,exact-windows/directwrite -- target/Markdown.plan
```

In **Message**, type `*future*` on the third line. Enter three backticks
on the first line. The word changes from italics to code. Press Ctrl+Z
to restore italics. All the punctuation stays visible and editable.
Links are text and never open a browser. Markdown uses software drawing
even with `gpu-fields`.

Paste a long paragraph ending in `**Monday**`. Type two letters
immediately. Windows can accept the letters while DirectWrite wraps
the paragraph. The caret returns when the new rows are ready. Undo
removes the letters together. In a very long paragraph with mixed
writing directions, expect a visible delay.

Inside a code block, edit a word or split a line. Only the changed
lines need a style check. Three consecutive backticks or tildes can
close the block and change the meaning of everything below it. In
ordinary text, keep blank lines between paragraphs to limit how far
the editor looks for a missing link bracket or emphasis marker.

In a long checklist, try two consecutive tasks. Type `- [ ] *Visit`
on one line and `the museum*` on the next. The words on both lines
are italic. Start the second line with `- [ ] ` to make a separate
task. The stars no longer pair. Undo to restore the continuation.

## Compare hardware and software field painting

To try hardware Direct2D for ordinary editable fields, run
`cargo run -p exact-windows-form --features gpu-fields` on Windows.
The form still copies the pixels to each child window through GDI.
For a focused plain field, both painters can save up to 1 MiB each
of ordinary and highlighted pixels. Moving a selection within the
painted area only copies pixels. Password fields use software.
If a draw fails, the field repaints in software. A previously working
target gets one retry on the next paint. Display changes and session
reconnects let the form try hardware again. Omit the feature for the
default software build.

Run each comparison alone in a signed-in session. Each uses a separate
desktop. The first two compare each edit with a fresh paint on the
same renderer. The tests edit beside emoji in a single line and a short
paragraph, at the end of a note and above a line that crosses the
edited columns. The tests also check each row of the highlight as
the selection grows over color emoji and right-to-left text, shrinks,
crosses the anchor and switches ends of the paragraph.
The third compares software and hardware pixels, selection and
accessibility geometry. The fourth times local editing through the
window copy in a single line and a five-line note. The fifth sends
display and session messages to the form and checks that a selection
and Undo survive a switch to software and back. All except the first
require hardware rendering.

```powershell
cargo test --profile host-dev -p exact-windows-form --test mixed device::seeded_tail_repaint_matches_a_fresh_field -- --ignored --nocapture
cargo test --profile host-dev -p exact-windows-form --features gpu-fields --test mixed device::seeded_hardware_repaint_matches_a_fresh_field -- --ignored --nocapture
cargo test -p exact-windows-form --features gpu-fields --test mixed device::seeded_device_field -- --ignored --nocapture
cargo test --profile host-dev -p exact-windows-form --features gpu-fields --test mixed device::paired_field_copy_cost -- --ignored --nocapture
cargo test --profile host-dev -p exact-windows-form --features gpu-fields --bin exact-windows-form seeded_display_change_recovers -- --ignored
```

## Check the editor

In Letter, type W after “Week” in the subject. Have a UI Automation
client call `SetValue` with the current text. Type X at the new caret.
Undo should remove X, then W. A text range over “plan” should still
read “plan” after each step. Check [Undo and Redo](editor/tests/tsf.rs)
and [vertical movement](tests/multiline/reflow/composition.rs)
in a signed-in Windows session.

```powershell
cargo test -p exact-windows-editor --test tsf seeded_same_value_separates_backspaces
cargo test -p exact-windows --test multiline seeded_unchanged_service_text_moves_the_caret -- --ignored
```

Run the [submission test](form/tests/desktop/actions.rs) alone in a
signed-in Windows session. It checks the submitted value, Undo, tab
order and button activation. A second process checks the button’s
UI Automation name and Invoke pattern. The hidden window needs
Windows text services even though the test sends no system input. For a [remote run](../../llp/1197.001-reusing-ssh-for-windows-tests.research.md),
launch the test in the interactive session.

```powershell
cargo test -p exact-windows-form --bin exact-windows-form seeded_hidden_submit -- --ignored
```

Run the [editing key test](form/tests/desktop/reflow.rs) alone in the
same signed-in session. It creates its own desktop, sets modifiers on
the [test thread](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setkeyboardstate)
and sends messages to the draft. It compares edits during wrapping with
the same edits on painted lines, then checks Undo, Tab and a length limit.

```powershell
cargo test -p exact-windows-form --bin exact-windows-form seeded_edit_keys_wait -- --ignored --nocapture
```

The contrast test runs on the same kind of isolated desktop. It uses
two test palettes and restores the live palette through a system color
notification. It leaves the Windows settings alone.

```powershell
cargo test -p exact-windows-form --bin exact-windows-form seeded_contrast_change -- --ignored
```

On a dedicated, unlocked Windows desktop, leave the keyboard and mouse idle
and run the following test by itself. It sends system input. If it stops
at `waiting for Subject focus`, check that the draft can reach the
foreground before investigating UI Automation. The first focus check
uses Win32 alone. A hosted runner can pass the editing key test above
and still lack foreground access.

A separate process opens the draft from a Unicode path, edits both
fields and checks undo. It tracks text and selection events, compares
the visible lines with the field bounds and checks a held text range
after the window closes. In a second draft,
it jumps to the end of a long paragraph, types a letter and undoes the
edit. At each selection event it checks the system caret before reading
the visible text. It also verifies the error for a truncated plan.
It then opens Profile and replaces
Display name through UI Automation. It checks the result, the 48-unit limit,
change notifications and keyboard undo. It tries to change the private
code and read it during and after editing. It also opens the menu by
mouse and keyboard, deletes a selection and uses Undo and Redo. During
two window resizes it checks that Notes follows the window while the
code keeps focus.

```powershell
cargo test -p exact-windows-form --test mixed seeded_ordinary -- --ignored
```

Run the next test alone on an unlocked desktop. It sends real keyboard
input to Profile and reads back the typed characters while the background
presenter holds a frame. Leave the keyboard and mouse idle. It checks
that the presenter skips a frame when the window size or scale has
changed before the copy. The scale change is simulated.

The test also writes 東京 directly through Windows text services. It checks
the pixels and the Contract response, then verifies that a selection
change redraws the field without sending another edit. It also supplies
synthetic clipboard text to the form. A late paste must be discarded
after a selection or focus change. Replacing one selected code grapheme
with another must leave the mask unchanged. The same test holds a frame
while typing and switching fields. It checks that 512 resize messages
leave room for the edits and that the final window size takes effect.
With the engine paused, the test also types 384 characters, changes
focus and resizes the window. It checks every UTF-16 edit and verifies
that two close requests deliver one close after the final edit.
The preview can hold 16,383 more events behind a full channel. It
exits with an error if that backlog fills or its strings would exceed
16 MiB.
It also drags in both directions in single-line and multiline fields,
changes focus and transfers mouse capture. A delayed timer message must
leave a later selection intact.

```powershell
cargo test --release -p exact-windows-form --bin exact-windows-form seeded_service -- --ignored --nocapture
```

The clipboard test needs a runner that can create a new noninteractive
[window station](https://learn.microsoft.com/en-us/windows/win32/winstation/window-stations).
It fails before touching a clipboard if it cannot isolate the test.
Run it separately from the interactive checks. It covers the 16 MiB
limit, padded allocations, invalid UTF-16 and the memory used to
convert a selection. The history tests need only the native Windows build.

```powershell
cargo test -p exact-windows-form --test clipboard -- --ignored --test-threads=1
cargo test -p exact-windows-editor --test history
```

## Open an app route

An optional URL selects the initial route. It defaults to `/`.

```powershell
cargo run -p contract --bin contract -- build apps/web-fixture/routes/links/app.contract --target windows -o target/links.plan
cargo run -p exact-windows -- target/links.plan /items/a
```

The heading should read **Item**. Click **About**, then press **Alt+Left**
to return to **Item**. The engine handles the app path and navigation history.
The preview does not launch an external browser or open additional windows.

## Verify the host

`cargo test -p exact-windows` exercises the display without opening a window.
On an unlocked Windows desktop, also run the following check.

```powershell
cargo test -p exact-windows --test window presented_hello_and_tally -- --ignored
```

The check compares visible pixels in Hello, the tally, a solid button and a
routed app against the CPU reference. It posts messages to the child windows,
cancels a simulated shutdown and verifies that each process closes cleanly.
Repeat with `--features warp` and `--features quads` before `--test window`
to check both DirectComposition builds. Keep the test windows unobscured.

On a dedicated, unlocked desktop, run this test separately. It moves the
pointer to the tally, clicks through the system input queue, checks capture
release and sends Tab and Enter while the tally has focus.

```powershell
cargo test -p exact-windows --test window system_input_and_capture -- --ignored
```

## Check the native editor

The [note field](tests/edit.contract) is the first Windows editing trial.
It uses the editor as a test dependency. The application runner keeps its
existing admission checks.

Run the document tests on any build host. On Windows this command also
checks TSF read locks, deferred write locks and callback order.

```powershell
cargo test -p exact-windows-editor
```

On Windows, compare word movement with a native Rich Edit control. The
test and the apps use the same Windows compatibility and DPI manifest.
Run with and without Chinese and Japanese language support. With both
dictionaries present, expect 766 matching movements. When Windows
reports language-neutral rules for either language, Rich Edit can move
by character. The test checks those steps and the editor's ICU word
boundaries independently and reports how many moves differ. It also
checks Japanese movement after an editor closes and a new thread opens
another editor.

The first command also checks a Japanese phrase between long runs of
tab-separated text. The phrase has the same word boundaries as it does
on its own. In the surrounding text, check that Ctrl+Right in
`ab_3.14` stops before and after the underscore.

The second command measures the first Ctrl+Left on a long line and 100
repeats. The first move prepares the whole line for Windows. The field
remembers up to 65,536 word positions for one unchanged line. Editing it
invalidates those positions. The timings exclude keyboard delivery,
layout and paint.

```powershell
cargo test -p exact-windows-editor --test words -- --nocapture
cargo test --release -p exact-windows-editor --test words repeated_word_movement_cost -- --ignored --nocapture
```

Compare one request to move across a Japanese note with pressing
Ctrl+Right or Ctrl+Left one word at a time. Check both directions.
Windows can supply different word counts depending on the installed
dictionary. Each grouped move must reach the same word as the
individual steps on that machine.

```powershell
cargo test --release -p exact-windows-editor --test words japanese_word_movement_cost -- --ignored --nocapture
```

On an interactive Windows desktop, check composition, readback and the
position of the first character through the system text services.

```powershell
cargo test -p exact-windows-editor --test tsf windows_text_services -- --ignored
```

Run the next check alone on a dedicated, unlocked desktop. Leave the field
unobscured on the primary display. It sends Unicode keyboard input while
the engine is held. It compares a 24 × 24 pixel patch of the desktop
against the field, then checks the sequence of Contract values after
release. The timing includes the cost of reading the desktop. It cannot
measure physical key travel or monitor scanout.

```powershell
cargo test --release -p exact-windows --test field -- --ignored --nocapture
```

Run the Japanese input check separately on a dedicated, unlocked desktop
with the Microsoft Japanese IME already loaded. Leave the keyboard idle.
The test switches the input language on its window thread, types `か`,
converts it to `カ` with F7 and commits with Enter. It starts a second
composition and checks that Escape restores the committed pixels. The
test then commits past the one-unit limit and checks that the editor
restores the previous value and accepts a new composition.

The reconversion cases use the [Microsoft IME key template](https://support.microsoft.com/en-us/windows/hardware/input-devices/microsoft-japanese-ime).
They select an existing カ, press Convert and F6, and commit か. The tests
check its position in a scrolled note and a single-line input. In the
input, nearby text should stay still and Undo should restore the original
selection and pixels. The tests restore the input mode and keyboard layout.

The placement test uses the Windows 11 conversion window at 100% scale.
It presses Space twice, changes the candidate with Down, returns to the
original with Up and checks that the window disappears after commit.
The two field positions must move the popup by exactly the same distance.

In a long single-line input, use Down and Up to return to the first
candidate. Check that its glyph has the same bounds. Press F7 and
Enter to commit カ. Up, Enter, Undo and Redo must each draw the field
without measuring it again.

The focus test switches to a private input window during conversion.
On return, one Undo removes the accepted character. With a zero-length
limit the original field must stay empty, with nothing to undo or redo.

```powershell
cargo test -p exact-windows --test japanese -- --ignored --test-threads=1
```

To try clause conversion in Profile, switch Display name to Japanese
hiragana input. Type `kyouhaiitenkidesu` and press Space. The current
clause should have a thicker underline. Right and Left move the thick
line between clauses. Enter removes both underlines.

The next test follows the same conversion from another process. It uses
UI Automation to read the whole composition and the active clause. It
checks the change events on conversion, commit, Escape and a commit past
the field limit. The private field must withhold the TextEdit pattern.
Run this test alone with the same Japanese keyboard setup.

```powershell
cargo test -p exact-windows-form --test mixed seeded_japanese -- --ignored
```

Run the emoji picker check alone on an unlocked Windows 11 test desktop
at 100% scale with the US English keyboard active. Leave the keyboard
idle. The test opens the system picker with Windows + period and selects
the Emoji tab. It searches for a fox and invokes the 🦊 item through UI
Automation. It replaces a selection, checks undo and redo, then repeats
with a shorter field limit. Windows can add the fox to recent emoji.

```powershell
cargo test -p exact-windows --test emoji -- --ignored
```

Check password masking and selection on any host. On Windows the same
command also checks that the provider denies access to the value.

```powershell
cargo test -p exact-windows-password
```

Run the [password field](tests/password.contract) check separately on a
dedicated, unlocked Windows desktop. It uses synthetic input, compares
the masked pixels for two different values and checks the clipboard
sequence without reading its contents. A second process queries the
test window and a native password control through UI Automation.
The test switches back to ordinary input before closing the window.

```powershell
cargo test -p exact-windows --test secure -- --ignored --nocapture
```

Measure isolated replacements and caret movement on the store. The second
test finds the previous and next grapheme near the end of a single
paragraph of up to 1,048,576 UTF-16 units. The timings exclude DirectWrite,
painting, the engine and delivery to the screen. The last command checks
every permitted restart against every reachable grapheme state.

```powershell
cargo test --release -p exact-windows-editor --test document single_character_replacement_cost -- --ignored --nocapture
cargo test --release -p exact-windows-editor --test document long_paragraph_navigation_cost -- --ignored --nocapture
cargo test --release -p exact-text --test unicode_conformance all_grapheme_restarts -- --ignored --nocapture
```

On Windows, measure single-character replacement through local paint.
Run this test alone on an unlocked desktop. Each sample replaces the
selected character. The test reports first use and 50 warm samples per
character. Timing starts at the first UTF-16 unit and ends at `GdiFlush`.
It excludes key delivery and desktop composition.

```powershell
cargo test --release -p exact-windows --test line -- --ignored --nocapture
```

To check [typing during layout](tests/multiline/reflow/dense.rs)
alone, run this command in a signed-in Windows session. The test
uses a separate desktop for its own window. It sends a second
letter both before and after the first goes to the layout worker.
It compares pixels, caret position, selection and text service hits
with fresh layout at four scales. It includes repeated Syriac and
Thaana words next to Arabic. The [font checks](editor/tests/shaping/reference.rs)
compare both caret positions at every UTF-16 offset, including after
a middle insertion. See [remote testing](../../llp/1197.001-reusing-ssh-for-windows-tests.research.md)
when running over SSH.

```powershell
cargo test --release -p exact-windows --test multiline seeded_dense_paragraph -- --ignored --nocapture
```

To compare [the edited field](tests/multiline/reflow/dense.rs)
with a fresh layout, run this test in a signed-in session. It types
one letter at a time, selects the paragraph and scrolls up twenty
rows and back at four scales. It checks the pixels, caret, text
service hits, selection bounds and the ranges used by UI Automation.
It runs on its own desktop.

```powershell
cargo test --profile host-dev -p exact-windows --features directwrite,quads --test multiline seeded_edit_and_scroll_across_a_wrapped_word -- --ignored
```

On an idle desktop, check wrapped lines, CRLF, range geometry after
scrolling, changes of scale and selection across short lines. Compare
arrow movement during layout against the painted DirectWrite field.
Check the caret across Hebrew and Arabic runs. The long paragraph test measures
one replacement and 100 arrow moves separately. Every move must put the
system caret at the correct position without reshaping. Compare the
result with a fresh paint.

[Select a long note](tests/multiline/reflow/jumps.rs) and compare it with
a short selection covering the visible rows. Check the pixels, text ranges
and bounds at the top, middle and end. The test also times three queries
together on a warm layout. It reads the visible text ranges, document
rectangles and selection bounds.

The [line range test](tests/multiline.rs) checks UI Automation
movement against text service rectangles. It inserts an emoji above
a wrapped line, changes CRLF to LF and widens the field. It also
compares moving 4,096 rows one at a time with moving the full distance
in one request. Run it on an isolated desktop in an optimized build.

```powershell
cargo test --profile host-dev -p exact-windows --features directwrite --test multiline seeded_line_ranges -- --ignored --nocapture
```

In a long document, a UI Automation client can move a range by many
paragraphs in one call. A line move counts the wraps in the current
view even when both endpoints are several screens away. Check a jump
to the middle of a wrapped paragraph from both ends of a note.

```powershell
cargo test --profile host-dev -p exact-windows --features directwrite --test multiline seeded_paragraph_ranges -- --ignored --nocapture
```

The [resize tests](tests/multiline/reflow.rs) restore a wrapped note
after several widths and two scales. Check the caret, text service hit
and sampled ink on each return. Reverse the drag by one step, then go
back to the starting width. The field can remember both sizes when
they fit and Undo and Redo leave both slots free. Then type, resize,
restore and undo.

For [color text](tests/multiline/reflow/jumps.rs), check the whole
field after resize, Undo and Redo. A return can reuse pixels until
a selection needs the same memory. A palette change, a new scroll
position or a replacement hardware target requires fresh pixels.

```powershell
cargo test --profile host-dev -p exact-windows --features directwrite --test multiline seeded_color_views -- --ignored
```

The decorated text measurement uses a 704 × 440 pixel area at 96 DPI with two decorated
spans per paragraph. With history enabled, it times 200 local edits
after 20 warmups in each of two documents. Each sample includes
selection, replacement, local DirectWrite layout, software painting
and `GdiFlush`. It excludes keyboard delivery, engine work and desktop
composition.

```powershell
cargo test --release -p exact-windows --test multiline -- --ignored --test-threads=1 --nocapture
```

On Windows, compare bounded DirectWrite analyzer calls with native
layout on long runs. The [shaping tests](editor/tests/shaping.rs)
check unbroken Latin, Arabic joining, combining marks and surrogate
pairs. They also refuse a join if adjacent calls disagree. Compare
an isolated line end with the same letters inside a longer run. A
different context can change a glyph or just its advance.

The [repeated-word check](editor/tests/shaping/retained.rs) inserts and
removes words in a wrapped paragraph. A word that moves keeps its font
handle. Check each line against fresh layout and compare line starts,
glyphs and advances with DirectWrite.

The [caret trial](editor/tests/shaping/keyboard.rs) starts with a
point on a wrapped line. Compare the UTF-16 offset, caret side, line
and horizontal position with DirectWrite. Insert through the Windows
store and undo. Check the edited caret and the restored lines. Include
spaces that wrap between Hebrew words. The right edge of a space can
give the correct screen position but the wrong insertion offset.

The [fallback checks](editor/tests/shaping/spans.rs) keep a letter and
its marks together when a font or script changes inside the grapheme.
For paragraphs with many short font runs, compare smaller requests
with [system fallback](editor/tests/shaping/reference.rs) over the
entire remaining text. Check each UTF-16 range, face and scale.
Repeating the same first character can still require a different font.
Compare identical short sources within one analysis and across edits.
For formatted paragraphs, [check glyphs and both sides of each caret](editor/tests/shaping/worker.rs)
against full system lookup. The [Markdown field test](form/tests/desktop/device.rs)
compares a fresh paint after changing a code fence, typing at the end
and scrolling a strikethrough as text wraps.
The [edit test](editor/tests/shaping/spans.rs) inserts and removes a
letter in the middle of a paragraph. It checks every range after the
shift and forces fresh requests when the language or font generation
changes. Keep this trial out of private fields.

[Check the bytes](editor/tests/shaping/context.rs) before reusing a
run. Removing a control can leave an empty request, and two buffers
can have the same length but different glyphs.

With Yu Gothic UI Regular installed, include the [recorded line ends](editor/tests/shaping/yu-gothic-ui.txt)
from [LLP 1197 D3](../../llp/1197-the-windows-host-in-exact3.rfc.md).
The shared breaker appends four Japanese characters, compares all six
positions with Chrome and removes the suffix. This check needs the
recorded font metrics. The form still uses native DirectWrite layout.

```powershell
cargo test --release -p exact-windows-editor --test shaping -- --include-ignored --nocapture
```

## Preview limits

Use trusted local plans. The preview checks the plan before creating a
window, including controls behind conditions and unopened routes.
`exact-windows` omits the editor. The default `exact-windows-form` build
opens fixed forms. Enable `apps` for routes, conditional fields and
the general display.
Images, application functions, HTTP, host commands, native modules and
explicit link targets remain outside the preview.

DirectWrite, text services, UI Automation, GPU composition and signed
app delivery still need qualification under
[LLP 1197](../../llp/1197-the-windows-host-in-exact3.rfc.md).
