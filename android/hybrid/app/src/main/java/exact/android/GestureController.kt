package exact.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RenderNode
import android.os.Build
import android.os.SystemClock
import android.view.Choreographer
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.roundToInt

internal fun GestureController.TransformState?.heightOr(layoutHeight: Float): Float {
    val sampled = this?.heightOverride ?: return layoutHeight
    return if (sampled.isFinite() && sampled >= 0f) sampled else layoutHeight
}

/**
 * UI-thread session-scoped gesture controller for the Android hybrid canvas (LLP 1215.002).
 *
 * Bridges Contract `gesture="..."` specs to Rust `HybridGestureSession`, drives 60/90/120Hz
 * springs via a shared `Choreographer.FrameCallback` (halting cleanly at rest), handles
 * multi-touch transforms in untransformed node-center coordinates, coordinates continuous
 * `scroll=handoff` with `ExactCanvasView`, and triggers zero-permission Android haptics.
 */
class GestureController(
    private val hostView: View,
    private val scene: SceneState,
    private val density: Float,
    private val touchSlopDp: Float,
    private val onCommit: (Int, Int, String) -> Unit,
    private val onAutoScroll: (SceneNode, Boolean) -> Unit = { _, _ -> },
    private val onTransformsChanged: () -> Unit = {},
) {
    internal var onTransformUpdated: (() -> Unit)? = null
    class TransformState {
        var tx: Float = 0f
        var ty: Float = 0f
        var scale: Float = 1f
        var rotateDeg: Float = 0f
        var opacity: Float = 1f
        var heightOverride: Float = Float.NaN

        internal fun readSample(values: DoubleArray) {
            tx = values[0].toFloat()
            ty = values[1].toFloat()
            scale = values[2].toFloat().coerceAtLeast(0.05f)
            rotateDeg = values[3].toFloat()
            opacity = values[4].toFloat().coerceIn(0f, 1f)
            heightOverride = values[5].toFloat()
        }

        fun hasNonIdentity(): Boolean =
            abs(tx) > 0.01f ||
                abs(ty) > 0.01f ||
                abs(scale - 1f) > 0.0005f ||
                abs(rotateDeg) > 0.01f ||
                abs(opacity - 1f) > 0.002f
    }

    enum class TouchDecision {
        PASS_THROUGH,
        CLAIMED,
        HANDOFF_SCROLL,
    }

    private enum class HandoffMode { NONE, UNDECIDED, SHEET, SCROLL }

    private var handle: Long = 0L
    private val canvasRoot get() = (hostView as? ExactCanvasView)?.renderRootOverride ?: 0
    private data class ScaleSlot(val generation: Int, val style: CanvasMotion, val sample: TransformState)
    private val scales = HashMap<Int, ScaleSlot>()
    private val photos = HashMap<Int, Int>()
    private val sheets = HashMap<Int, Int>()
    private val delivered = HashMap<Int, PhotoSize>()
    private val pending = HashSet<Int>()
    private val settlements = HashMap<Int, Runnable>()

    // A no-op or refused action produces no scene change. The owner still settles it.
    internal fun heightSettlement(id: Int): (() -> Unit)? {
        val binding = registrations[id] ?: return null
        if (binding.kind != HEIGHT_HANDLE) return null
        val settle = object : Runnable {
            override fun run() {
                if (settlements[id] !== this || registrations[id] !== binding) return
                settlements.remove(id)
                hostView.removeCallbacks(this)
                val now = nowSeconds()
                syncTarget(id, binding, now)
                sampleAllNow(now)
                ensureAnimating()
            }
        }
        settlements.put(id, settle)?.let { hostView.removeCallbacks(it) }
        // Only an unresponsive owner reaches the deadline. A late callback
        // cannot change a newer drag or a recycled target.
        hostView.postDelayed(settle, 500L)
        return settle::run
    }

    private val registrations = HashMap<Int, MotionBinding>(8)
    private val transforms = HashMap<Int, TransformState>(8)
    private val handoffBounds = HashMap<Int, FloatArray>(4)
    private val tmp6 = DoubleArray(6)
    private val tmp2 = DoubleArray(2)
    private val tmp3 = DoubleArray(3)
    private val tmpNodes4 = LongArray(4)
    private val tmpVals9 = DoubleArray(9)
    private val startNs = SystemClock.uptimeMillis() * 1_000_000L
    private var lastNowS = 0.0
    private var lastFrameS = 0.0

    // Reorder host state (LLP 1215.004): private overlay RenderNode, additive sibling offsets, auto-scroll.
    private val reorderSiblingOffsets = HashMap<Int, Float>(16)
    private val composedTransforms = HashMap<Int, TransformState>(16)
    private val initialScrollReported = HashSet<Int>(4)
    private var reorderArmed = false
    private var reorderDragging = false
    private var reorderActive = false
    private var reorderPointerId = -1
    private var autoScrollListId = 0
    var hiddenReorderRowId: Int = 0
        private set
    private var liftedActive = false
    private var liftedOriginRowId = 0
    private var liftedOriginX = 0f
    private var liftedOriginY = 0f
    private var liftedOriginW = 0f
    private var liftedOriginH = 0f
    private var liftedDx = 0f
    private var liftedDy = 0f
    private var liftedScale = 1f
    private var liftedElevation = 0f
    private var liftedOpacity = 1f
    private var overlayCapturedRowId = 0
    private var overlayCapturedW = 0
    private var overlayCapturedH = 0
    private val overlayRenderNode = RenderNode("reorder-overlay")
    private var overlayBitmap: Bitmap? = null
    private val overlayShadowPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }

    private var animating = false
    private var activeHitChain: LongArray = EMPTY_LONGS
    private var activeTargetNodeId: Int = 0
    private var anchorCenterXDp: Float = 0f
    private var anchorCenterYDp: Float = 0f
    private var gestureRecognized = false
    private val activePointerIds = ArrayList<Int>(4)

    // Continuous scroll=handoff coordination with ExactCanvasView's inner scrollable.
    private var handoffMode = HandoffMode.NONE
    private var handoffSheetId = 0
    private var handoffScrollId = 0
    private var handoffDownY = 0f
    private var handoffLastY = 0f
    private var handoffPointerId = -1

    private val frameCallback = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!animating || handle == 0L) {
                animating = false
                lastFrameS = 0.0
                return
            }
            val nowS = nowSeconds()
            val dt = if (lastFrameS > 0.0) (nowS - lastFrameS).coerceIn(0.0, 0.05) else 0.0
            lastFrameS = nowS
            Native.gestureAdvance(handle, nowS)
            deliverGestures()
            var anyActive = stepReorderAutoScroll(nowS, dt)
            if (sampleReorderNow(nowS)) anyActive = true
            if (sampleVisuals(nowS)) anyActive = true
            hostView.invalidate()
            if (EXACT_NATIVE_VIEWS_ENABLED) {
                onTransformUpdated?.let { if (registrations.isNotEmpty() || scales.isNotEmpty() || reorderActive || hasReorderLists()) it() }
            }
            if (anyActive) {
                Choreographer.getInstance().postFrameCallback(this)
            } else {
                animating = false
                lastFrameS = 0.0
                onTransformsChanged()
            }
        }
    }

    fun hasReorderLists(): Boolean = scene.reorderLists.isNotEmpty()

    fun isAnimating(): Boolean = animating

    fun hasActiveTransforms(): Boolean {
        if (animating || reorderSiblingOffsets.isNotEmpty()) return true
        for (t in transforms.values) {
            if (t.hasNonIdentity() || !t.heightOverride.isNaN()) return true
        }
        for (slot in scales.values) {
            if (slot.sample.hasNonIdentity() || !slot.sample.heightOverride.isNaN()) return true
        }
        return false
    }

    fun isReorderAutoScrolling(): Boolean = autoScrollListId != 0

    // Motion has first refusal. Never race its dp threshold with the canvas pixel threshold.
    fun reserveNamedPan(dx: Float, dy: Float, scrolling: Boolean): Boolean {
        val kind = registrations[activeTargetNodeId]?.kind ?: return false
        if (kind == 0) return false
        if (kind == PHOTO_HANDLE || dy >= dx) return true
        if (scrolling) {
            val now = nowSeconds()
            for (pid in activePointerIds) stepPointer(pid, PHASE_CANCEL, 0f, 0f, now, EMPTY_LONGS)
            resetTouchState()
        }
        return false
    }

    fun hasGestures(): Boolean = registrations.isNotEmpty() || hasReorderLists() || reorderActive || liftedActive

    fun transformFor(nodeId: Int): TransformState? {
        if (transforms.isEmpty() && scales.isEmpty() && reorderSiblingOffsets.isEmpty()) {
            return scene.transforms.visual(nodeId, null)
        }
        val direct = registrations[nodeId]?.kind == 0
        val sample = dynamicTransform(nodeId, direct)
        // A direct gesture already observes the authored angle through the engine.
        return if (direct && sample != null) sample else scene.transforms.visual(nodeId, sample)
    }

    private fun dynamicTransform(nodeId: Int, direct: Boolean): TransformState? {
        val photo = photos[nodeId]
        val sheet = sheets[nodeId]
        val base = when {
            direct -> transforms[nodeId]
            photo != null -> transforms[photo]
            else -> scales[nodeId]?.sample
        }
        val height = if (!direct && sheet != null) transforms[sheet]?.heightOverride else null
        val rdy = reorderSiblingOffsets[nodeId]
        if (height == null && (rdy == null || abs(rdy) <= 0.01f)) return base
        val out = composedTransforms.getOrPut(nodeId) { TransformState() }
        if (base != null) {
            out.tx = base.tx
            out.ty = base.ty + (rdy ?: 0f)
            out.scale = base.scale
            out.rotateDeg = base.rotateDeg
            out.opacity = base.opacity
            out.heightOverride = base.heightOverride
        } else {
            out.tx = 0f
            out.ty = rdy ?: 0f
            out.scale = 1f
            out.rotateDeg = 0f
            out.opacity = 1f
            out.heightOverride = Float.NaN
        }
        if (height != null) out.heightOverride = height
        return out
    }

    fun syncFromScene() {
        if (handle == 0L && scene.motionIds.isEmpty() && scene.gestureNodeIds.isEmpty() &&
            scene.reorderLists.isEmpty()) return
        val ids = scene.gestureNodeIds.toMutableSet()
        val scaleIds = HashSet<Int>()
        for (id in scene.motionIds) {
            val node = scene.nodes[id] ?: continue
            if (node.hasGesture) ids.add(id)
            if (node.motion?.hasTransform == true) scaleIds.add(id)
        }
        val wantHandle = ids.isNotEmpty() || scaleIds.isNotEmpty() || scene.reorderLists.isNotEmpty()
        if (!wantHandle && registrations.isEmpty() && scales.isEmpty() &&
            !reorderActive && !liftedActive && reorderSiblingOffsets.isEmpty()) return
        if (handle == 0L && wantHandle) {
            handle = Native.gestureCreate(touchSlopDp.toDouble())
        }
        val h = handle
        if (h == 0L) return

        val now = nowSeconds()
        val next = HashMap<Int, MotionBinding>()
        for (id in ids) {
            val node = scene.nodes[id] ?: continue
            val binding = scene.motionBinding(node, canvasRoot) ?: continue
            if (binding.kind != HEIGHT_HANDLE && binding.spec.isEmpty()) continue
            next[id] = binding
            if (binding.kind != HEIGHT_HANDLE) scaleIds.remove(binding.target)
        }
        val priorScales = HashMap<Int, Float>()
        for ((id, source) in photos) {
            val old = registrations[source] ?: continue
            if (id in scaleIds && scene.nodes[id]?.generation == old.path.getOrNull(old.path.size - 2)?.second) {
                priorScales[id] = transforms[source]?.scale ?: 1f
            }
        }
        var lostTouchTarget = false
        var detachedNonIdentity = false
        val it = registrations.entries.iterator()
        while (it.hasNext()) {
            val (id, registered) = it.next()
            if (next[id] != registered) {
                settlements.remove(id)?.let { hostView.removeCallbacks(it) }
                delivered.remove(id)
                pending.remove(id)
                composedTransforms.remove(registered.target)
                Native.gestureDetachNode(h, id.toLong())
                it.remove()
                val removed = transforms.remove(id)
                if (removed != null && (removed.hasNonIdentity() || !removed.heightOverride.isNaN())) {
                    detachedNonIdentity = true
                }
                composedTransforms.remove(id)
                handoffBounds.remove(id)
                if (id.toLong() in activeHitChain) lostTouchTarget = true
            }
        }
        if (lostTouchTarget) {
            for (pid in activePointerIds) stepPointer(pid, PHASE_CANCEL, 0f, 0f, now, EMPTY_LONGS)
            resetTouchState()
        }
        if (detachedNonIdentity) {
            onTransformsChanged()
        }

        val slots = scales.iterator()
        while (slots.hasNext()) {
            val (id, slot) = slots.next()
            if (id !in scaleIds || scene.nodes[id]?.generation != slot.generation) {
                if (scene.nodes[id]?.generation == slot.generation) priorScales[id] = slot.sample.scale
                Native.gestureDetachNode(h, scaleKey(id))
                slots.remove()
                composedTransforms.remove(id)
                onTransformsChanged()
            }
        }
        photos.clear()
        sheets.clear()
        for ((id, binding) in next) {
            val node = scene.nodes[id] ?: continue
            if (id !in registrations) {
                val gid = Native.gestureRegisterDsl(h, id.toLong(), binding.spec, binding.kind == HEIGHT_HANDLE)
                if (gid <= 0) continue
                registrations[id] = binding
                transforms[id] = TransformState()
                if (Native.gestureHandoffBounds(h, id.toLong(), tmp2)) {
                    handoffBounds[id] = floatArrayOf(tmp2[0].toFloat(), tmp2[1].toFloat())
                }
            }
            if (binding.kind != 0) {
                val writers = if (binding.kind == PHOTO_HANDLE) photos else sheets
                val other = writers[binding.target]
                if (other == null || id == activeTargetNodeId || (other != activeTargetNodeId && id < other)) {
                    writers[binding.target] = id
                }
                if (other != null || next[binding.target]?.kind == 0) {
                    android.util.Log.w("Exact", "Competing gesture handles for node ${binding.target}")
                }
                val live = registrations.getValue(id)
                if (binding.kind == PHOTO_HANDLE) {
                    queueGeometry(id, live)
                    priorScales[binding.target]?.let { setScale(id.toLong(), it, null, now) }
                }
                syncTarget(id, live, now)
                continue
            }
            val smask = node.gestureStyleMask
            if (smask != 0 && registrations.containsKey(id)) {
                val nowS = nowSeconds()
                var wake = false
                if ((smask and (1 shl 0)) != 0) {
                    if (Native.gestureObserveStyle(h, id.toLong(), 0, node.gestureAuthoredTx.toDouble(), node.gestureAuthoredTy.toDouble(), nowS)) wake = true
                }
                if ((smask and (1 shl 1)) != 0) {
                    if (Native.gestureObserveStyle(h, id.toLong(), 1, node.gestureAuthoredScale.toDouble(), 0.0, nowS)) wake = true
                }
                if ((smask and (1 shl 2)) != 0) {
                    if (Native.gestureObserveStyle(h, id.toLong(), 2, node.gestureAuthoredRot.toDouble(), 0.0, nowS)) wake = true
                }
                if ((smask and (1 shl 3)) != 0) {
                    if (Native.gestureObserveStyle(h, id.toLong(), 3, node.gestureAuthoredOpacity.toDouble(), 0.0, nowS)) wake = true
                }
                if ((smask and (1 shl 4)) != 0) {
                    if (Native.gestureObserveStyle(h, id.toLong(), 4, node.gestureAuthoredHeight.toDouble(), 0.0, nowS)) wake = true
                }
                if (wake) ensureAnimating()
            }
        }

        for (id in scaleIds) {
            val node = scene.nodes[id] ?: continue
            val m = node.motion ?: continue
            val old = scales[id]
            if (old?.style == m) continue
            val start = priorScales[id] ?: if (old == null && node.mountedAt != scene.revision && m.timing != null) 1f else null
            start?.let { setScale(scaleKey(id), it, null, now) }
            setScale(scaleKey(id), m.scale, m, now)
            scales[id] = ScaleSlot(node.generation, m, old?.sample ?: TransformState())
        }
        syncReorderToNative(h)
        if (sampleVisuals(now)) ensureAnimating()
        if (registrations.isEmpty() && scales.isEmpty() && !reorderActive && !liftedActive && reorderSiblingOffsets.isEmpty()) {
            stopAnimation()
        }
    }

    // Style-only samples never enter the hit chain or occupy a real scene node id.
    private fun scaleKey(id: Int) = (1L shl 32) + id.toLong()

    private fun setScale(key: Long, scale: Float, m: CanvasMotion?, now: Double) {
        val animate = Build.VERSION.SDK_INT < 26 || android.animation.ValueAnimator.areAnimatorsEnabled()
        val timing = m?.timing?.takeIf { animate }
        check(Native.gestureSetScale(handle, key, scale.toDouble(), timing?.curve ?: -1,
            timing?.duration?.toDouble() ?: 0.0, timing?.delay?.toDouble() ?: 0.0, timing?.p1?.toDouble() ?: 0.0,
            timing?.p2?.toDouble() ?: 0.0, timing?.p3?.toDouble() ?: 0.0, timing?.p4?.toDouble() ?: 0.0, now))
    }

    private fun syncTarget(id: Int, binding: MotionBinding, now: Double) {
        val node = scene.nodes[binding.target] ?: return
        if (binding.kind == HEIGHT_HANDLE) {
            if (id in settlements) return
            Native.gestureObserveStyle(handle, id.toLong(), 4, node.height.toDouble(), 0.0, now)
        } else if (binding.kind == PHOTO_HANDLE) {
            val m = node.motion
            Native.gestureObserveStyle(handle, id.toLong(), 0, m?.tx?.toDouble() ?: 0.0, m?.ty?.toDouble() ?: 0.0, now)
            Native.gestureObserveStyle(handle, id.toLong(), 1, m?.scale?.toDouble() ?: 1.0, 0.0, now)
        }
    }

    private fun queueGeometry(id: Int, binding: MotionBinding) {
        val size = scene.geometry(binding) ?: return
        if (size == delivered[id] || !pending.add(id)) return
        hostView.post {
            if (registrations[id] !== binding || !pending.remove(id)) return@post
            val node = scene.nodes[id] ?: return@post
            if (scene.motionBinding(node, canvasRoot) != binding) return@post
            val latest = scene.geometry(binding) ?: return@post
            if (latest == delivered[id]) return@post
            delivered[id] = latest
            onCommit(id, binding.kind, latest.payload())
        }
    }

    private fun sampleVisuals(now: Double): Boolean {
        var active = false
        for ((id, sample) in transforms) {
            if (Native.gestureSampleTransform(handle, id.toLong(), now, tmp6)) active = true
            sample.readSample(tmp6)
        }
        for ((id, slot) in scales) {
            if (Native.gestureSampleTransform(handle, scaleKey(id), now, tmp6)) active = true
            slot.sample.readSample(tmp6)
            // The scene applies authored translation before the scale sample.
            if (!scene.transforms.hasTransform(id)) {
                slot.sample.tx = slot.style.tx
                slot.sample.ty = slot.style.ty
            }
        }
        return active
    }

    private fun syncReorderToNative(h: Long) {
        val nowS = nowSeconds()
        val activeLists = HashSet<Int>(scene.reorderLists.size)
        val out = ByteArrayOutputStream(256)
        val scratch = ByteBuffer.allocate(36).order(ByteOrder.LITTLE_ENDIAN)
        fun writeU32(v: Int) {
            scratch.clear(); scratch.putInt(v); out.write(scratch.array(), 0, 4)
        }
        fun writeF32(v: Float) {
            scratch.clear(); scratch.putFloat(v); out.write(scratch.array(), 0, 4)
        }
        fun writeStr(s: String) {
            val b = s.toByteArray(StandardCharsets.UTF_8)
            writeU32(b.size)
            if (b.isNotEmpty()) out.write(b)
        }

        val liveLists = ArrayList<Pair<ReorderListMeta, SceneNode>>(scene.reorderLists.size)
        for (list in scene.reorderLists) {
            val node = scene.nodes[list.node] ?: continue
            liveLists.add(list to node)
            activeLists.add(list.node)
            if (initialScrollReported.add(list.node) && node.isScrollable) {
                onAutoScroll(node, true)
            }
        }
        initialScrollReported.retainAll(activeLists)

        writeU32(liveLists.size)
        for ((list, node) in liveLists) {
            val origin = computeRootOrigin(node)
            writeU32(list.node)
            writeU32(list.totalCount)
            writeF32(origin[0])
            writeF32(origin[1])
            writeF32(node.width)
            writeF32(node.height)
            writeF32(node.scrollY)
            writeF32(node.maxScrollY)
            writeF32(maxOf(node.contentHeight, node.height))
            writeStr(list.listId)
            writeStr(list.group)
            val liveSlots = ArrayList<Pair<ReorderSlotMeta, SceneNode>>(list.slots.size)
            for (slot in list.slots) {
                val rn = scene.nodes[slot.rowNode] ?: continue
                if (rn.height > 0f) liveSlots.add(slot to rn)
            }
            writeU32(liveSlots.size)
            for ((slot, rn) in liveSlots) {
                writeU32(slot.rowNode)
                writeU32(slot.logicalIndex)
                writeF32(rn.y)
                writeF32(rn.height)
                writeStr(slot.key)
            }
        }
        writeU32(scene.reorderHandles.size)
        for (rh in scene.reorderHandles) {
            writeU32(rh.handleNode)
            writeU32(rh.rowNode)
            writeU32(rh.listNode)
            out.write(if (rh.disabled) 1 else 0)
        }
        val prevHidden = hiddenReorderRowId
        val hadOffsets = reorderSiblingOffsets.isNotEmpty()
        reorderActive = Native.gestureSyncReorder(h, out.toByteArray(), nowS)
        deliverGestures()
        val vis = sampleReorderNow(nowS)
        if (reorderActive || vis) {
            ensureAnimating()
        } else if (prevHidden != hiddenReorderRowId || hadOffsets != reorderSiblingOffsets.isNotEmpty()) {
            onTransformsChanged()
        }
        scheduleDeadline(nowS)
    }

    private fun computeRootOrigin(node: SceneNode): FloatArray {
        val rootOverride = (hostView as? ExactCanvasView)?.renderRootOverride ?: 0
        if (rootOverride != 0 && node.id == rootOverride) return floatArrayOf(0f, 0f)
        var x = node.x
        var y = node.y
        var pid = node.parentId
        var steps = 0
        while (pid != 0 && steps < MAX_SCENE_DEPTH) {
            val p = scene.nodes[pid] ?: break
            if (rootOverride != 0 && pid == rootOverride) {
                if (p.isScrollable) {
                    x -= p.scrollX
                    y -= p.scrollY
                }
                break
            }
            x += p.x - if (p.isScrollable) p.scrollX else 0f
            y += p.y - if (p.isScrollable) p.scrollY else 0f
            pid = p.parentId
            steps++
        }
        return floatArrayOf(x, y)
    }

    fun rejectReorderHold() {
        val h = handle
        if (h == 0L) return
        val nowS = nowSeconds()
        Native.gestureReorderRejectHold(h, nowS)
        if (sampleReorderNow(nowS)) ensureAnimating()
        onTransformUpdated?.invoke()
        hostView.invalidate()
        onTransformsChanged()
    }

    private fun stepReorderAutoScroll(nowS: Double, dt: Double): Boolean {
        val h = handle
        if (h == 0L) return false
        if (Native.gestureReorderAutoscroll(h, tmp3) && abs(tmp3[2]) > 0.5) {
            val listId = tmp3[0].toInt()
            val vel = tmp3[2]
            val listNode = scene.nodes[listId]
            if (listNode != null && listNode.isScrollable) {
                val prev = listNode.scrollY
                val next = (prev + (vel * dt).toFloat()).coerceIn(0f, listNode.maxScrollY)
                if (abs(next - prev) > 0.05f) {
                    listNode.scrollY = next
                    Native.gestureReorderStepScroll(h, listId.toLong(), next.toDouble(), nowS)
                    onAutoScroll(listNode, false)
                }
                autoScrollListId = listId
                return true
            }
        }
        if (autoScrollListId != 0) {
            val prevNode = scene.nodes[autoScrollListId]
            autoScrollListId = 0
            if (prevNode != null) onAutoScroll(prevNode, true)
        }
        return false
    }

    private fun sampleReorderNow(nowS: Double): Boolean {
        val h = handle
        if (h == 0L) return false
        val lifted = Native.gestureReorderLifted(h, nowS, tmpNodes4, tmpVals9)
        liftedActive = lifted
        if (lifted) {
            liftedOriginRowId = tmpNodes4[0].toInt()
            hiddenReorderRowId = tmpNodes4[2].toInt()
            liftedOriginX = tmpVals9[0].toFloat()
            liftedOriginY = tmpVals9[1].toFloat()
            liftedOriginW = tmpVals9[2].toFloat()
            liftedOriginH = tmpVals9[3].toFloat()
            liftedDx = tmpVals9[4].toFloat()
            liftedDy = tmpVals9[5].toFloat()
            liftedScale = tmpVals9[6].toFloat().coerceAtLeast(0.05f)
            liftedElevation = tmpVals9[7].toFloat().coerceIn(0f, 1f)
            liftedOpacity = tmpVals9[8].toFloat().coerceIn(0f, 1f)
        } else {
            liftedOriginRowId = 0
            hiddenReorderRowId = 0
            overlayCapturedRowId = 0
            overlayBitmap?.recycle()
            overlayBitmap = null
        }

        reorderSiblingOffsets.clear()
        var siblingActive = false
        val raw = Native.gestureReorderSiblingOffsets(h, nowS)
        if (raw != null && raw.isNotEmpty()) {
            siblingActive = raw[raw.size - 1] > 0.5
            var i = 0
            while (i + 1 < raw.size - 1) {
                val rowId = raw[i].toInt()
                val dy = raw[i + 1].toFloat()
                if (abs(dy) > 0.01f) {
                    reorderSiblingOffsets[rowId] = dy
                }
                i += 2
            }
        }
        reorderActive = lifted || siblingActive || autoScrollListId != 0
        return reorderActive
    }

    fun drawReorderOverlay(
        canvas: Canvas,
        drawRowBody: (Canvas, SceneNode) -> Unit,
    ) {
        if (!liftedActive || liftedOriginW <= 0f || liftedOriginH <= 0f) return
        val wPx = liftedOriginW * density
        val hPx = liftedOriginH * density
        val rw = ceil(wPx).toInt().coerceAtLeast(1)
        val rh = ceil(hPx).toInt().coerceAtLeast(1)
        val hw = canvas.isHardwareAccelerated
        if (overlayCapturedRowId != liftedOriginRowId || overlayCapturedW != rw || overlayCapturedH != rh) {
            val src = scene.nodes[liftedOriginRowId]
            if (src != null) {
                if (hw) {
                    overlayRenderNode.setPosition(0, 0, rw, rh)
                    val rec = overlayRenderNode.beginRecording(rw, rh)
                    drawRowBody(rec, src)
                    overlayRenderNode.endRecording()
                } else {
                    overlayBitmap?.recycle()
                    val bmp = Bitmap.createBitmap(rw, rh, Bitmap.Config.ARGB_8888)
                    val bc = Canvas(bmp)
                    drawRowBody(bc, src)
                    overlayBitmap = bmp
                }
                overlayCapturedRowId = liftedOriginRowId
                overlayCapturedW = rw
                overlayCapturedH = rh
            }
        }
        if (overlayCapturedRowId == 0) return
        val leftPx = (liftedOriginX + liftedDx) * density
        val topPx = (liftedOriginY + liftedDy) * density
        val save = canvas.save()
        canvas.translate(leftPx, topPx)
        if (liftedScale != 1f) {
            canvas.scale(liftedScale, liftedScale, wPx * 0.5f, hPx * 0.5f)
        }
        if (liftedElevation > 0.01f) {
            val shadowAlpha = (liftedElevation * liftedOpacity * 48f).roundToInt().coerceIn(0, 255)
            overlayShadowPaint.color = shadowAlpha shl 24
            val spread = 3f * density * liftedElevation
            val offY = 6f * density * liftedElevation
            canvas.drawRoundRect(
                -spread, offY - spread * 0.5f, wPx + spread, hPx + offY + spread,
                10f * density, 10f * density, overlayShadowPaint,
            )
        }
        if (liftedOpacity < 0.999f) {
            canvas.saveLayerAlpha(0f, 0f, wPx, hPx, (liftedOpacity * 255f).roundToInt().coerceIn(0, 255))
        }
        if (hw && overlayRenderNode.hasDisplayList()) {
            canvas.drawRenderNode(overlayRenderNode)
        } else {
            overlayBitmap?.let { canvas.drawBitmap(it, 0f, 0f, null) }
        }
        canvas.restoreToCount(save)
    }

    fun reorderAvailableActions(handleNode: Int): Array<String>? {
        val h = handle
        if (h == 0L) return null
        return Native.gestureReorderActions(h, handleNode.toLong())
    }

    fun performReorderAction(handleNode: Int, kind: Int, targetListNode: Long): Boolean {
        val h = handle
        if (h == 0L) return false
        val ok = Native.gestureReorderStepAction(h, handleNode.toLong(), kind, targetListNode, nowSeconds())
        if (ok) deliverGestures()
        return ok
    }

    fun onTouchEvent(
        event: MotionEvent,
        hitGestureChain: IntArray,
        hitScrollId: Int,
    ): TouchDecision {
        val h = handle
        if (h == 0L || (!hasReorderLists() && !reorderActive && registrations.isEmpty())) {
            return TouchDecision.PASS_THROUGH
        }

        // Priority reorder handle routing (LLP 1215.004 D7).
        if (hasReorderLists() || reorderArmed || reorderDragging) {
            val reorderDecision = stepReorderTouch(h, event, hitGestureChain)
            if (reorderDecision != null) return reorderDecision
        }

        if (registrations.isEmpty()) return TouchDecision.PASS_THROUGH

        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                resetTouchState()
                if (hitGestureChain.isEmpty()) return TouchDecision.PASS_THROUGH

                activeHitChain = LongArray(hitGestureChain.size) { hitGestureChain[it].toLong() }
                activeTargetNodeId = hitGestureChain[0]
                val binding = registrations[activeTargetNodeId]
                if (binding?.kind == PHOTO_HANDLE) photos[binding.target] = activeTargetNodeId
                if (binding?.kind == HEIGHT_HANDLE) sheets[binding.target] = activeTargetNodeId
                computeUntransformedCenter(binding?.target ?: activeTargetNodeId)

                val sheetId = findHandoffSheet(hitGestureChain)
                val pid = event.getPointerId(0)
                activePointerIds.add(pid)
                val nowS = nowSeconds()

                if (sheetId != 0 && hitScrollId != 0 && sheetId != hitScrollId) {
                    handoffSheetId = sheetId
                    handoffScrollId = hitScrollId
                    handoffDownY = event.y
                    handoffLastY = event.y
                    handoffPointerId = pid
                    val bounds = handoffBounds[sheetId]!!
                    val minDetent = bounds[0]
                    val sheetTy = transforms[sheetId]?.ty ?: 0f
                    val scrollY = scene.nodes[hitScrollId]?.scrollY ?: 0f
                    val atFull = sheetTy <= minDetent + 2.0f

                    if (atFull && scrollY > 0.5f) {
                        handoffMode = HandoffMode.SCROLL
                        return TouchDecision.HANDOFF_SCROLL
                    } else if (atFull) {
                        handoffMode = HandoffMode.UNDECIDED
                        stepPointer(pid, PHASE_DOWN, event.x, event.y, nowS, activeHitChain)
                        return TouchDecision.HANDOFF_SCROLL
                    } else {
                        handoffMode = HandoffMode.SHEET
                        stepPointer(pid, PHASE_DOWN, event.x, event.y, nowS, activeHitChain)
                        return TouchDecision.PASS_THROUGH
                    }
                }

                stepPointer(pid, PHASE_DOWN, event.x, event.y, nowS, activeHitChain)
                return TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_POINTER_DOWN -> {
                if (activeHitChain.isEmpty()) return TouchDecision.PASS_THROUGH
                val idx = event.actionIndex
                val pid = event.getPointerId(idx)
                if (!activePointerIds.contains(pid)) activePointerIds.add(pid)
                val st = stepPointer(pid, PHASE_DOWN, event.getX(idx), event.getY(idx), nowSeconds(), activeHitChain)
                if (st == STATE_BEGAN || st == STATE_CHANGED || activePointerIds.size >= 2) {
                    gestureRecognized = true
                }
                return if (gestureRecognized) TouchDecision.CLAIMED else TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_MOVE -> {
                if (activeHitChain.isEmpty()) return TouchDecision.PASS_THROUGH
                val nowS = nowSeconds()

                if (handoffMode != HandoffMode.NONE) {
                    return stepHandoffMove(event, nowS)
                }

                var recognizedNow = gestureRecognized
                for (i in 0 until event.pointerCount) {
                    val pid = event.getPointerId(i)
                    if (!activePointerIds.contains(pid)) continue
                    val st = stepPointer(pid, PHASE_MOVE, event.getX(i), event.getY(i), nowS, EMPTY_LONGS)
                    if (st == STATE_BEGAN || st == STATE_CHANGED) {
                        recognizedNow = true
                    }
                }
                gestureRecognized = recognizedNow
                if (gestureRecognized) {
                    sampleAllNow(nowS)
                    ensureAnimating()
                    return TouchDecision.CLAIMED
                }
                return TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_POINTER_UP -> {
                if (activeHitChain.isEmpty()) return TouchDecision.PASS_THROUGH
                val idx = event.actionIndex
                val pid = event.getPointerId(idx)
                activePointerIds.remove(pid)
                val nowS = nowSeconds()
                stepPointer(pid, PHASE_UP, event.getX(idx), event.getY(idx), nowS, EMPTY_LONGS)
                drainCommits()
                sampleAllNow(nowS)
                ensureAnimating()
                return if (gestureRecognized) TouchDecision.CLAIMED else TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_UP -> {
                if (activeHitChain.isEmpty()) return TouchDecision.PASS_THROUGH
                val nowS = nowSeconds()
                if (handoffMode == HandoffMode.SCROLL) {
                    resetTouchState()
                    return TouchDecision.HANDOFF_SCROLL
                }
                if (handoffMode == HandoffMode.UNDECIDED) {
                    val pid = event.getPointerId(0)
                    stepPointer(pid, PHASE_CANCEL, event.x, event.y, nowS, EMPTY_LONGS)
                    resetTouchState()
                    return TouchDecision.PASS_THROUGH
                }
                val wasRecognized = gestureRecognized
                val idx = event.actionIndex
                val pid = event.getPointerId(idx)
                stepPointer(pid, PHASE_UP, event.getX(idx), event.getY(idx), nowS, EMPTY_LONGS)
                drainCommits()
                sampleAllNow(nowS)
                ensureAnimating()
                resetTouchState()
                return if (wasRecognized) TouchDecision.CLAIMED else TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_CANCEL -> {
                if (activeHitChain.isEmpty()) return TouchDecision.PASS_THROUGH
                val nowS = nowSeconds()
                if (handoffMode != HandoffMode.SCROLL) {
                    for (pid in activePointerIds) {
                        stepPointer(pid, PHASE_CANCEL, event.x, event.y, nowS, EMPTY_LONGS)
                    }
                    sampleAllNow(nowS)
                    ensureAnimating()
                }
                resetTouchState()
                return TouchDecision.PASS_THROUGH
            }
        }
        return TouchDecision.PASS_THROUGH
    }

    private fun stepReorderTouch(
        h: Long,
        event: MotionEvent,
        hitGestureChain: IntArray,
    ): TouchDecision? {
        val nowS = nowSeconds()
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                reorderArmed = false
                reorderDragging = false
                reorderPointerId = -1
                if (hitGestureChain.isEmpty()) return null
                var hasHandle = false
                for (id in hitGestureChain) {
                    if (scene.nodes[id]?.isReorderHandle == true) {
                        hasHandle = true
                        break
                    }
                }
                if (!hasHandle) return null
                val pid = event.getPointerId(0)
                val chain = LongArray(hitGestureChain.size) { hitGestureChain[it].toLong() }
                val bits = Native.gestureReorderStepPointer(
                    h, pid, PHASE_DOWN,
                    (event.x / density).toDouble(), (event.y / density).toDouble(), nowS, chain,
                )
                deliverGestures()
                if ((bits and 2) != 0) {
                    reorderArmed = true
                    reorderPointerId = pid
                    return TouchDecision.PASS_THROUGH
                }
                return null
            }

            MotionEvent.ACTION_MOVE -> {
                if (!reorderArmed) return null
                val idx = event.findPointerIndex(reorderPointerId)
                if (idx < 0) return null
                val bits = Native.gestureReorderStepPointer(
                    h, reorderPointerId, PHASE_MOVE,
                    (event.getX(idx) / density).toDouble(), (event.getY(idx) / density).toDouble(), nowS, EMPTY_LONGS,
                )
                deliverGestures()
                if ((bits and 4) != 0) {
                    reorderDragging = true
                    sampleReorderNow(nowS)
                    ensureAnimating()
                    onTransformUpdated?.invoke()
                    hostView.invalidate()
                    return TouchDecision.CLAIMED
                }
                if ((bits and 2) == 0) {
                    reorderArmed = false
                    reorderDragging = false
                    reorderPointerId = -1
                    return null
                }
                return TouchDecision.PASS_THROUGH
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!reorderArmed) return null
                val phase = if (event.actionMasked == MotionEvent.ACTION_UP) PHASE_UP else PHASE_CANCEL
                val idx = event.findPointerIndex(reorderPointerId).coerceAtLeast(0)
                val wasDragging = reorderDragging
                Native.gestureReorderStepPointer(
                    h, reorderPointerId, phase,
                    (event.getX(idx) / density).toDouble(), (event.getY(idx) / density).toDouble(), nowS, EMPTY_LONGS,
                )
                reorderArmed = false
                reorderDragging = false
                reorderPointerId = -1
                deliverGestures()
                val prevHidden = hiddenReorderRowId
                val hadOffsets = reorderSiblingOffsets.isNotEmpty()
                val vis = sampleReorderNow(nowS)
                if (vis) {
                    ensureAnimating()
                } else if (wasDragging || prevHidden != hiddenReorderRowId || hadOffsets != reorderSiblingOffsets.isNotEmpty()) {
                    onTransformsChanged()
                }
                scheduleDeadline(nowS)
                onTransformUpdated?.invoke()
                hostView.invalidate()
                return if (wasDragging) TouchDecision.CLAIMED else null
            }
        }
        return null
    }

    private fun stepHandoffMove(event: MotionEvent, nowS: Double): TouchDecision {
        val scrollNode = scene.nodes[handoffScrollId]
        val dyPx = event.y - handoffLastY
        handoffLastY = event.y
        val totalDyDp = (event.y - handoffDownY) / density
        val pid = if (handoffPointerId >= 0) handoffPointerId else event.getPointerId(0)

        when (handoffMode) {
            HandoffMode.UNDECIDED -> {
                if (abs(totalDyDp) < touchSlopDp * 0.5f) {
                    stepPointer(pid, PHASE_MOVE, event.x, event.y, nowS, EMPTY_LONGS)
                    return TouchDecision.HANDOFF_SCROLL
                }
                if (totalDyDp < 0f) {
                    // Dragging UP while already at Full -> scroll inner list!
                    stepPointer(pid, PHASE_CANCEL, event.x, event.y, nowS, EMPTY_LONGS)
                    handoffMode = HandoffMode.SCROLL
                    return TouchDecision.HANDOFF_SCROLL
                } else {
                    // Dragging DOWN at top of inner list -> pull sheet down!
                    handoffMode = HandoffMode.SHEET
                    gestureRecognized = true
                    stepPointer(pid, PHASE_MOVE, event.x, event.y, nowS, EMPTY_LONGS)
                    sampleAllNow(nowS)
                    ensureAnimating()
                    return TouchDecision.CLAIMED
                }
            }

            HandoffMode.SCROLL -> {
                val curScrollY = scrollNode?.scrollY ?: 0f
                if (curScrollY <= 0.5f && dyPx > 1f) {
                    // Seamless continuous handoff from top of inner scroll -> pull sheet down!
                    handoffMode = HandoffMode.SHEET
                    gestureRecognized = true
                    stepPointer(pid, PHASE_DOWN, event.x, event.y, nowS, activeHitChain)
                    stepPointer(pid, PHASE_MOVE, event.x, event.y + touchSlopDp * density, nowS, EMPTY_LONGS)
                    sampleAllNow(nowS)
                    ensureAnimating()
                    return TouchDecision.CLAIMED
                }
                return TouchDecision.HANDOFF_SCROLL
            }

            HandoffMode.SHEET -> {
                val st = stepPointer(pid, PHASE_MOVE, event.x, event.y, nowS, EMPTY_LONGS)
                if (st == STATE_BEGAN || st == STATE_CHANGED) {
                    gestureRecognized = true
                }
                sampleAllNow(nowS)
                ensureAnimating()
                return if (gestureRecognized) TouchDecision.CLAIMED else TouchDecision.PASS_THROUGH
            }

            HandoffMode.NONE -> return TouchDecision.PASS_THROUGH
        }
    }

    private fun findHandoffSheet(chain: IntArray): Int {
        for (id in chain) {
            if (handoffBounds.containsKey(id)) return id
        }
        return 0
    }

    private fun computeUntransformedCenter(nodeId: Int) {
        val node = scene.nodes[nodeId] ?: run {
            anchorCenterXDp = 0f
            anchorCenterYDp = 0f
            return
        }
        val rootOverride = (hostView as? ExactCanvasView)?.renderRootOverride ?: 0
        if (rootOverride != 0 && nodeId == rootOverride) {
            anchorCenterXDp = node.width * 0.5f
            anchorCenterYDp = node.height * 0.5f
            return
        }
        var ax = node.x + node.width * 0.5f
        var ay = node.y + node.height * 0.5f
        var pid = node.parentId
        var steps = 0
        while (pid != 0 && steps < MAX_SCENE_DEPTH) {
            val p = scene.nodes[pid] ?: break
            if (rootOverride != 0 && pid == rootOverride) {
                if (p.isScrollable) {
                    ax -= p.scrollX
                    ay -= p.scrollY
                }
                break
            }
            ax += p.x - if (p.isScrollable) p.scrollX else 0f
            ay += p.y - if (p.isScrollable) p.scrollY else 0f
            pid = p.parentId
            steps++
        }
        anchorCenterXDp = ax
        anchorCenterYDp = ay
    }

    private fun stepPointer(
        pointerId: Int,
        phase: Int,
        xPx: Float,
        yPx: Float,
        timeS: Double,
        hitNodes: LongArray,
    ): Int {
        val h = handle
        if (h == 0L) return STATE_POSSIBLE
        val xDp = (xPx / density).toDouble()
        val yDp = (yPx / density).toDouble()
        val relX = xDp - anchorCenterXDp.toDouble()
        val relY = yDp - anchorCenterYDp.toDouble()
        val viewWDp = (hostView.width / density).toDouble().coerceAtLeast(1.0)
        val isRtl = hostView.layoutDirection == View.LAYOUT_DIRECTION_RTL
        val left = xDp.coerceAtLeast(0.0)
        val right = (viewWDp - xDp).coerceAtLeast(0.0)
        val leading = if (isRtl) right else left
        val trailing = if (isRtl) left else right
        val state = Native.gestureStepPointer(
            h, pointerId, phase, relX, relY, timeS, leading, trailing, hitNodes,
        )
        deliverGestures()
        if (phase == PHASE_CANCEL || phase == PHASE_UP) {
            for (id in activeHitChain) {
                val binding = registrations[id.toInt()] ?: continue
                if (binding.kind != 0) syncTarget(id.toInt(), binding, timeS)
            }
        }
        scheduleDeadline(timeS)
        return state
    }

    private var pendingDeadlineS = -1.0
    private val deadlineRunnable = Runnable {
        val h = handle
        val target = pendingDeadlineS
        pendingDeadlineS = -1.0
        if (h == 0L || target < 0.0) return@Runnable
        val advanceS = maxOf(nowSeconds(), target)
        lastNowS = advanceS
        val st = Native.gestureAdvance(h, advanceS)
        if (st == STATE_BEGAN || st == STATE_CHANGED) {
            gestureRecognized = true
            ensureAnimating()
        }
        deliverGestures()
        sampleAllNow(advanceS)
        scheduleDeadline(advanceS)
    }

    private fun scheduleDeadline(nowS: Double) {
        hostView.removeCallbacks(deadlineRunnable)
        pendingDeadlineS = -1.0
        val h = handle
        if (h == 0L) return
        val d = Native.gestureNextDeadline(h)
        if (d < 0.0) return
        pendingDeadlineS = d
        val delayMs = ceil((d - nowS) * 1000.0).toLong().coerceAtLeast(1L)
        hostView.postDelayed(deadlineRunnable, delayMs)
    }

    private fun sampleAllNow(nowS: Double) {
        val h = handle
        if (h == 0L) return
        if (sampleReorderNow(nowS)) ensureAnimating()
        sampleVisuals(nowS)
        hostView.invalidate()
        onTransformsChanged()
        onTransformUpdated?.let { if (registrations.isNotEmpty() || scales.isNotEmpty() || reorderActive || hasReorderLists()) it() }
    }

    private fun drainCommits() {
        val h = handle
        if (h == 0L) return
        val flat = Native.gestureTakeCommits(h) ?: return
        var i = 0
        while (i + 2 < flat.size) {
            val nodeId = flat[i].toIntOrNull()
            val wireKind = flat[i + 1].toIntOrNull()
            val payload = flat[i + 2]
            i += 3
            if (nodeId != null && wireKind != null) {
                onCommit(nodeId, wireKind, payload)
            }
        }
    }

    private fun deliverGestures() {
        val h = handle
        if (h == 0L) return
        Native.gestureTakeHaptics(h)?.forEach { wire ->
            val constant = when (wire) {
                0 -> HapticFeedbackConstants.CLOCK_TICK
                1 -> HapticFeedbackConstants.KEYBOARD_TAP
                2 -> HapticFeedbackConstants.CONTEXT_CLICK
                else -> if (Build.VERSION.SDK_INT >= 30) {
                    HapticFeedbackConstants.CONFIRM
                } else {
                    HapticFeedbackConstants.CONTEXT_CLICK
                }
            }
            hostView.performHapticFeedback(constant)
        }
        drainCommits()
    }

    private fun ensureAnimating() {
        if (!animating && handle != 0L && (scales.isNotEmpty() || registrations.isNotEmpty() || reorderActive || liftedActive || hasReorderLists())) {
            animating = true
            Choreographer.getInstance().postFrameCallback(frameCallback)
        }
    }

    private fun stopAnimation() {
        if (animating) {
            animating = false
            Choreographer.getInstance().removeFrameCallback(frameCallback)
        }
    }

    private fun resetTouchState() {
        activeHitChain = EMPTY_LONGS
        activeTargetNodeId = 0
        gestureRecognized = false
        activePointerIds.clear()
        handoffMode = HandoffMode.NONE
        handoffSheetId = 0
        handoffScrollId = 0
        handoffPointerId = -1
    }

    private fun nowSeconds(): Double {
        val t = ((SystemClock.uptimeMillis() * 1_000_000L - startNs).coerceAtLeast(0L)) / 1_000_000_000.0
        if (t > lastNowS) lastNowS = t
        return lastNowS
    }

    fun destroy() {
        hostView.removeCallbacks(deadlineRunnable)
        pendingDeadlineS = -1.0
        stopAnimation()
        val h = handle
        handle = 0L
        if (h != 0L) {
            Native.gestureDestroy(h)
        }
        overlayBitmap?.recycle()
        overlayBitmap = null
        overlayCapturedRowId = 0
        reorderSiblingOffsets.clear()
        composedTransforms.clear()
        initialScrollReported.clear()
        scales.clear()
        sheets.clear()
        photos.clear()
        for (it in settlements.values) hostView.removeCallbacks(it)
        settlements.clear()
        delivered.clear()
        pending.clear()
        registrations.clear()
        transforms.clear()
        handoffBounds.clear()
    }

    companion object {
        private val EMPTY_LONGS = LongArray(0)
        private const val PHASE_DOWN = 0
        private const val PHASE_MOVE = 1
        private const val PHASE_UP = 2
        private const val PHASE_CANCEL = 3

        private const val STATE_POSSIBLE = 0
        private const val STATE_BEGAN = 1
        private const val STATE_CHANGED = 2
    }
}
