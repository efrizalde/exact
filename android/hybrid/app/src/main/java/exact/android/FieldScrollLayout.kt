package exact.android

import android.content.Context
import android.view.InputDevice
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.widget.EditText
import android.widget.FrameLayout
import kotlin.math.abs

// Remember each viewport for this focus only. A scroll report or edit with the
// same geometry must leave the user's offset alone.
internal class FieldFocus(private val id: Int, private val generation: Int) {
    private var revision = -1L
    private val heights = HashMap<Int, Pair<Int, Float>>(2)

    inline fun reveal(scene: SceneState, root: Int, scroll: (SceneNode, Float) -> Unit): Boolean {
        if (revision == scene.revision) return false
        revision = scene.revision
        val field = scene.nodes[id] ?: return false
        if (!field.isEditable || field.isDisabled || field.width <= 0f || field.height <= 0f ||
            !isCanvasTargetLive(scene, id, generation, root)
        ) return false
        var node = field
        var top = 0f
        var moved = false
        while (node.id != root) {
            top += node.y + scene.transforms.dy(node)
            node = scene.nodes[node.parentId] ?: break
            if (!node.isScrollable) continue
            val seen = heights[node.id]
            if (seen?.first != node.generation || seen.second != node.height) {
                heights[node.id] = node.generation to node.height
                if (node.canScrollY && node.height > 0f && !node.inert) {
                    val space = (node.height - field.height).coerceAtLeast(0f)
                    val y = node.scrollY.coerceIn(top - space, top).coerceIn(0f, node.maxScrollY)
                    if (y != node.scrollY) {
                        scroll(node, y)
                        moved = true
                    }
                }
            }
            top -= node.scrollY
        }
        return moved
    }
}

// Keep the stream on the common parent once the canvas takes it. Scrolling can
// move the original editor under a footer and remove it before the finger lifts.
internal open class FieldScrollLayout(context: Context) : FrameLayout(context) {
    private class Contact(
        val edit: EditText,
        val scene: SceneState,
        val canvas: ExactCanvasView,
        val id: Int,
        val generation: Int,
        val hit: CanvasHitResult,
        val x: Float,
        val y: Float,
    ) {
        var scrolling = false

        fun canHandOff(dx: Float, dy: Float): Boolean {
            if (dx >= abs(dy) || edit.canScrollVertically(if (dy < 0) 1 else -1)) return false
            if (!isCanvasTargetLive(scene, id, generation, canvas.renderRootOverride)) return false
            val lock = hit.choose(scene, dx, abs(dy))
            return lock.axis == ExactCanvasView.SCROLL_AXIS_Y && scene.nodes[lock.nodeId]?.canScrollY == true
        }
    }

    private var contact: Contact? = null

    fun watch(edit: EditText, id: Int, scene: SceneState, canvas: ExactCanvasView) {
        edit.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN && event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                scene.scrollableIds.isNotEmpty()
            ) {
                val field = scene.nodes[id] ?: return@setOnTouchListener false
                val hit = CanvasHitResult()
                var node = field
                for (depth in 0 until scene.nodes.size) {
                    hit.include(node)
                    if (node.id == canvas.renderRootOverride) break
                    node = scene.nodes[node.parentId] ?: break
                }
                if (hit.scrollId != 0) {
                    contact = Contact(edit, scene, canvas, id, field.generation, hit, event.x + edit.left, event.y + edit.top)
                }
            }
            false
        }
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) contact = null
        val c = contact ?: return super.dispatchTouchEvent(event)
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) contact = null
        val canvas = c.canvas
        if (!c.scrolling) {
            if (action != MotionEvent.ACTION_MOVE || event.pointerCount != 1 || c.edit.parent !== this ||
                event.eventTime - event.downTime >= ViewConfiguration.getLongPressTimeout()
            ) {
                contact = null
                return super.dispatchTouchEvent(event)
            }
            val dx = abs(event.x - c.x)
            val dy = event.y - c.y
            if (maxOf(dx, abs(dy)) <= canvas.touchSlop) return super.dispatchTouchEvent(event)
            if (!c.canHandOff(dx, dy)) {
                contact = null
                return super.dispatchTouchEvent(event)
            }
            val cancel = MotionEvent.obtain(event)
            try {
                cancel.action = MotionEvent.ACTION_CANCEL
                super.dispatchTouchEvent(cancel)
            } finally {
                cancel.recycle()
            }
            c.scrolling = true
            val down = MotionEvent.obtain(
                event.downTime, event.downTime, MotionEvent.ACTION_DOWN,
                c.x - canvas.left, c.y - canvas.top, event.metaState,
            )
            try {
                down.source = event.source
                canvas.handleTouch(down, c.hit)
            } finally {
                down.recycle()
            }
        }
        val mapped = MotionEvent.obtain(event)
        try {
            mapped.offsetLocation(-canvas.left.toFloat(), -canvas.top.toFloat())
            return canvas.onTouchEvent(mapped)
        } finally {
            mapped.recycle()
        }
    }
}
