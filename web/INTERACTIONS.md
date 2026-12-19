<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Browser interactions

## Early input

A person can type, tick or press before a page's script has run. On an admitted page Exact records those acts as early input and delivers them in order once the script runs: each action receives the values its controls showed when it was pressed, and each change reaches its reader once.

A page is admitted only when every control and every button on it is plain. A control is plain when: (1) its `value` or `checked` reads one state directly, that state is the page's own (a state of the root component, or of a component placed once and not inside a `for`), and no other control reads it; (2) its `input` or `change` action only stores its argument in that state, with no branch, call or second assignment, nothing else assigns that state, and a text field has an `input` action, not `change` alone; (3) nothing else about it reads a state that a control or a press changes: not `disabled` or any other attribute or style, not an option or child, not an `if`, `match` or `for` around it, not an element around it, and not the route when a press navigates; (4) it is not inside a `for`. A `button`, and a checkbox, range or `select` with a `press`, is plain by (3), and its action reads controls' states directly, not through a `derive`. A `press` on a text field or another element is not plain, nor is a checkbox, range or `select` with a reader on a page with no `press` or `submit`.

A page outside these conditions still builds and works, without the recorder: a press made before the script runs is not replayed and no control is repaired early. The build says so in a `note:` line after `pass: Built N files`, naming the row `early-control-interference`, each page, the condition that failed and the original Contract file, line and column to edit. The `--json` result includes that range in `control_needs` as `early_input_source`. This note is informational and expected for forms that clear inputs after submit, presets sharing a slider slot, tab strips styled by selection, or master-detail editors. To earn the early-input recorder on a simple form page, bind each control's `value` or `checked` to its own state, make its reader only store its argument there, read a text field with `input`, let nothing else about a control or a button read state a control or a press changes, and read state directly in a button's action.

## Keyboard focus in groups

Use `button role="tab"` in a `tablist`, `button role="radio"` directly inside a `radiogroup`, or buttons inside a `menu`. Arrows move focus within the group and skip disabled members. Radio arrows press the new radio, so bind its `press` action to update `aria-checked`. A menu takes Up and Down. A tab list takes Left and Right, or Up and Down with `aria-orientation="vertical"`. A key handler on the group or one of its members takes over navigation.

A tab list whose tabs can disappear or become disabled keeps one Tab stop. Removing or disabling the focused tab moves focus to the next enabled tab, or back one at the end. Selection stays under the app's control. The same recovery works for a toolbar whose buttons bind `tabindex`. Write its arrow keys in a `keydown` action and keep the index in state within the bounds of the list. An explicit `focus(id)` in the action takes precedence.

## Declare editor shortcuts

Add `"web_shortcuts": {}` to the manifest and give each action button an `aria-keyshortcuts` chord such as `"Space"`. The document dispatches a matching chord to the first visible, enabled button in the active modal or app. A button reached by Tab keeps its native Space and Enter activation. A pointer-focused toolbar button lets the app claim Space. A game receives unclaimed keys.

To allow a chord while editing text or on repeated keydown, list its exact authored spelling in the manifest, for example `"web_shortcuts": {"in_editors":["Control+k","Meta+k"],"repeat":["ArrowRight"]}`. Composition and keys already claimed by another handler pass through.

To keep a mounted action available while its toolbar is collapsed, list the button’s Contract `id` in `web_shortcuts.when_hidden`, for example `["next-frame","previous-frame"]`. Visible matches take priority. The same modal, disabled, repeat and editing rules apply.

With `web_routes.client_shell`, an unfocused page sends body key events to the single visible, active element with a `navigate` handler. An open modal blocks this fallback. The capture handler can stop the key before it reaches the bubble handler. On a same-origin link with a `press` handler, that action owns plain clicks. Modified clicks, downloads and explicit link targets keep the browser default unless the action cancels it.

## Reference a dynamic target

Set `"web_mounted_references": true` in the manifest if an invoker, ARIA reference or dialog command names an ID that changes or mounts conditionally. This requires JavaScript. A keyed row keeps the authored DOM ID while it is the only copy. If more copies mount, each gets its own row ID. The browser sets the reference when it finds one matching element in the mount or keyed row. It removes the reference if that target disappears or becomes ambiguous. With this option, `showModal` and `close` look for a unique dialog after the turn commits. A missing or ambiguous target leaves the turn's state changes in place.

## Dismiss a dialog

Bind `close=dismissed` on the `dialog` to handle Escape, light dismissal with `closedby="any"`, and a native `command="close"` button. To keep the modal open, bind `cancel` and call `preventDefault()` in that action. After a successful save, call `close("dialog-id")` from the mutation’s completion action. If two dialogs share a selection slot, clear it in the close handler only when it still identifies that dialog.

## Show a tooltip

For a delayed hint, give its element `id="hint" role="tooltip" popover="manual"` and reference it from the control with `aria-describedby="hint"`. Inside a dialog, put both elements in that dialog. In a keyed list, give each row its own pair. The browser shows the hint near the pointer after 380 ms or centered on a keyboard-focused control after 180 ms. Escape dismisses the hint and keeps focus on the control.

After Tab, moving the pointer inside another control replaces the pending or visible keyboard tooltip with that control’s delayed hint. A dialog that reopens under a stationary pointer keeps its keyboard hint centered on the focused control.

Use `aria-controls="hint"` when the hint repeats the button's accessible name. Use `aria-describedby` for additional help. To show the current platform's shortcut, give the button its actual chords, for example `aria-keyshortcuts="Control+Z Meta+Z"`, and set `show_shortcuts` in the manifest. A visual hint will display ⌘Z on Apple platforms and Ctrl+Z elsewhere.

```json
{"web_tooltips":{"dismiss_on_keydown":true,"placement":"below","viewport_inset":12,"show_shortcuts":true}}
```

With these settings, any key dismisses a pending or open hint and continues to its usual handler. Escape closes the active dialog, and shortcuts can still activate their buttons. A below-first hint flips above when space runs out. The inset reserves space on all four sides, in CSS pixels. A long hint wraps to its available width and fits within the available height.

Set `web_tooltips.ignore_drags` to `true` to prevent hover hints from opening as you drag across controls. Set `web_tooltips.dismiss_on_background_move` to `true` to cancel a pending or visible keyboard hint when the pointer moves over the page background. Keyboard focus stays on the control. Both settings default to `false`.

Set `web_tooltips.focus_delay_ms` and `hover_delay_ms` to choose each delay in milliseconds. With `follow_on_resize: true`, a focused or hovered hint follows its target while the viewport or target resizes. Set `pointer_center_max_width: 160` to center pointer hints on controls up to 160 CSS pixels wide. Wider controls use the pointer’s entry position.

## Preview another app

A fixed preview needs only its URL, sandbox and title.

```contract
iframe src="https://preview.example.org/" sandbox="allow-scripts" title="Phone preview" width=320 height=480
```

For a bound URL or a frame with `allow-same-origin`, declare the preview server in `app.json`, for example `"web_previews": {"origin": "http://localhost:4911"}`. For multiple servers, use `"web_previews": {"origins": ["http://localhost:4911", "http://localhost:4912"]}`. Publish again to change the list.

Serve the editor on a different port. Use HTTPS in deployment. An HTTP preview that retains its origin also needs an HTTP editor.

```contract
iframe src=previewUrl sandbox="allow-scripts allow-same-origin" title="Phone preview" load=loaded message=ready
```

The preview document replies through the port the editor sends on load. Compare the sender with the configured editor origin and parent window.

```js
window.addEventListener("message", event => {
  if (event.origin === editorOrigin && event.source === parent &&
      event.data === "exact-preview-connect" && event.ports[0]) {
    event.ports[0].postMessage("ready");
  }
});
```

The Contract `ready` action receives the string from that frame. Navigating to a new URL or removing a frame retires its previous document.
