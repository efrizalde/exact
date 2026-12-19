package exact.android

import android.view.inputmethod.InputMethodManager
import java.nio.ByteBuffer

internal const val FIELD_COMMANDS = true

// One counter per surface invalidates requests still waiting for window focus.
internal open class FieldCommandHost {
    var focusCommand = 0L
}

internal fun ExactFieldHost.applyFieldCommand(id: Int) {
    if (!isSurfaceActive()) return
    if (id == 0) {
        focusCommand++
        val edit = bindings.values.firstOrNull { it.view.isFocused }?.view ?: return
        edit.clearFocus()
        edit.context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(edit.windowToken, 0)
        return
    }
    val binding = bindings[id] ?: return
    val node = scene.nodes[id] ?: return
    val generation = node.generation
    val edit = binding.view
    // A shown dialog has a view root before its first traversal attaches the editor.
    if (binding.generation != generation || node.inert || node.isCovered || node.isDisabled ||
        node.isReadonlyField || !edit.isShown || !edit.requestFocus()
    ) return
    val command = ++focusCommand
    savedFocusByScope.remove(scene.enclosingEntryVisit(id))
    // Let Android attach the input connection first. A later command in the
    // same action may already have moved focus or closed this editor.
    if (edit.showSoftInputOnFocus) edit.postWithWindowFocus {
        if (command == focusCommand && isSurfaceActive() && bindings[id] === binding &&
            binding.generation == generation && scene.nodes[id]?.generation == generation &&
            edit.hasWindowFocus() && edit.isFocused && edit.showSoftInputOnFocus
        ) {
            edit.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(edit, 0)
        }
    }
}

internal fun ByteBuffer.blursSurface(surface: Int, top: Int): Boolean =
    surface == top && (position() + 4 until limit() step 24).any { getInt(it) == 4 }

// Pass each run of reveals, including its insets, to the canvas in authored order.
internal inline fun ByteBuffer.applyFieldCommands(reveal: (ByteBuffer, Boolean) -> Unit, focus: (Int) -> Unit) {
    val end = limit()
    var start = position()
    // Only the last reveal may start a glide, even with field commands in between.
    var last = end - 24
    while (last >= start && getInt(last + 4) >= 3) last -= 24
    while (start < end) {
        if (getInt(start + 4) >= 3) {
            focus(getInt(start))
            start += 24
        } else {
            position(start)
            do {
                start += 24
            } while (start < end && getInt(start + 4) < 3)
            limit(start)
            reveal(this, start > last)
            limit(end)
        }
    }
    position(end)
}
