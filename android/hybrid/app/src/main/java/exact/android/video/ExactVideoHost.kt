package exact.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Outline
import android.graphics.Rect
import android.graphics.SurfaceTexture
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.net.Uri
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

internal const val EXACT_VIDEO_CONTROLS_ENABLED = ExactVideoControls.ENABLED

/**
 * Native Android `<video>` host (`TextureView` + `MediaPlayer`) placed behind a hardware-layered
 * transparent-punch-hole `ExactCanvasView` so overlays, scrims, and HUD controls composite cleanly
 * on top while vertical scrolling, clipping, gesture transforms, and rounded corners stay
 * synchronized (`LLP 1042`, `P9`, `P12`).
 */
internal class ExactVideoHost(
    private val context: Context,
    private val rootLayout: FrameLayout,
    private val scene: SceneState,
    private val canvasView: ExactCanvasView,
    private val address: (String) -> String,
) {
    val enabled: Boolean = true

    internal data class VideoSpec(
        val flags: Int,
        val fit: Int,
        val src: String,
    ) {
        val paused: Boolean get() = (flags and (1 shl 0)) != 0
        val loop: Boolean get() = (flags and (1 shl 1)) != 0
        val muted: Boolean get() = (flags and (1 shl 2)) != 0
        val bundled: Boolean get() = (flags and (1 shl 4)) != 0
        val controls: Boolean get() = (flags and FLAG_CONTROLS) != 0
    }

    private class VideoBinding(
        val nodeId: Int,
        val view: TextureView,
        var generation: Int,
    ) {
        var player: MediaPlayer? = null
        var surface: Surface? = null
        var controls: ExactVideoControls? = null
        var userPausedOverride: Boolean? = null
        var userMutedOverride: Boolean? = null
        var prepared: Boolean = false
        var completed: Boolean = false
        var videoWidth: Int = 0
        var videoHeight: Int = 0
        var spec: VideoSpec = VideoSpec(1, 0, "")
        var appliedLoop: Boolean = false
        var appliedMuted: Boolean = false
        var appliedPaused: Boolean = true
        var appliedLifecyclePaused: Boolean = false
        var hasAppliedPlayback: Boolean = false
        var leftPx: Int = Int.MIN_VALUE
        var topPx: Int = Int.MIN_VALUE
        var widthPx: Int = -1
        var heightPx: Int = -1
        var radiusPx: Float = -1f
        var alpha: Float = 1f
        var scale: Float = 1f
        var rotation: Float = 0f
        var clipRect: Rect? = null
        var surfaceReady: Boolean = false
    }

    private val specs = HashMap<Int, VideoSpec>(4)
    private val bindings = HashMap<Int, VideoBinding>(4)
    private val savedPositions = VideoPositionStore()
    private val ancestors = HashSet<Int>(16)
    private var visibleAncestors: HashSet<Int>? = null
    private val paintOrder = ArrayList<Int>(4)
    private var pausedByLifecycle = false
    private var destroyed = false
    private var hardwareLayerInstalled = false

    init {
        if (EXACT_VIDEO_CONTROLS_ENABLED) {
            scene.videoControls = { id -> bindings[id]?.controls }
        }
    }

    fun clear() {
        val hadSpecs = specs.isNotEmpty()
        for (aid in ancestors) {
            scene.nodes[aid]?.renderDirty = true
        }
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            visibleAncestors?.let { vis ->
                for (aid in vis) {
                    scene.nodes[aid]?.renderDirty = true
                }
                vis.clear()
            }
        }
        specs.clear()
        ancestors.clear()
        if (EXACT_NATIVE_VIEWS_ENABLED && hadSpecs && scene.trackNativeViews) {
            scene.nativeViewLayoutSeq++
        }
    }

    /** Full reset used on decode failure before requesting a fresh snapshot. */
    fun resetAll() {
        clear()
        savedPositions.clear()
    }

    fun isVideoAncestor(nodeId: Int): Boolean =
        if (EXACT_NATIVE_VIEWS_ENABLED) visibleAncestors?.contains(nodeId) == true else ancestors.contains(nodeId)

    fun isAnyVideoSpecAncestor(nodeId: Int): Boolean =
        specs.containsKey(nodeId) || ancestors.contains(nodeId)

    fun hasLiveVideoSpec(nodeId: Int): Boolean = specs.containsKey(nodeId)

    fun isVideoVisible(nodeId: Int): Boolean = bindings.containsKey(nodeId)

    fun punchVideoDescendants(
        canvas: Canvas,
        container: SceneNode,
        wPx: Float,
        hPx: Float,
        density: Float,
        viewHeightPx: Float,
        hiddenReorderRowId: Int,
        transformFor: (Int) -> GestureController.TransformState?,
        punchLeaf: (Canvas, SceneNode, Float, Float) -> Unit,
    ) {
        punchVideoDescendants(
            canvas = canvas,
            scene = scene,
            container = container,
            wPx = wPx,
            hPx = hPx,
            density = density,
            viewHeightPx = viewHeightPx,
            hiddenReorderRowId = hiddenReorderRowId,
            transformFor = transformFor,
            ancestorCheck = ::isVideoAncestor,
            punchLeaf = punchLeaf,
            isVisible = if (EXACT_NATIVE_VIEWS_ENABLED) ::isVideoVisible else { _ -> true },
        )
    }

    /** Parse optional trailing `EXVD` video delta block emitted by `android/hybrid/src/video.rs`. */
    fun applyTail(buf: ByteBuffer) {
        if (buf.remaining() < 4) {
            rebuildAncestors()
            return
        }
        val pos = buf.position()
        val magic = buf.int
        if (magic != VIDEO_TAIL_MAGIC) {
            buf.position(pos)
            rebuildAncestors()
            return
        }
        check(buf.remaining() >= 9) { "truncated EXVD video tail header" }
        val whole = buf.get().toInt() != 0
        var membershipChanged = false
        if (whole) {
            if (specs.isNotEmpty()) membershipChanged = true
            clear()
        }
        val remCount = buf.int
        check(remCount >= 0 && remCount.toLong() * 4L <= buf.remaining().toLong()) {
            "invalid EXVD removal count $remCount"
        }
        for (i in 0 until remCount) {
            val removedId = buf.int
            if (specs.remove(removedId) != null) membershipChanged = true
            savedPositions.remove(removedId)
        }
        check(buf.remaining() >= 4) { "truncated EXVD upsert count" }
        val upsertCount = buf.int
        check(upsertCount >= 0) { "invalid EXVD upsert count $upsertCount" }
        for (i in 0 until upsertCount) {
            check(buf.remaining() >= 13) { "truncated EXVD video row header" }
            val nodeId = buf.int
            val flags = buf.int
            val fit = buf.get().toInt() and 0xFF
            val slen = buf.int
            check(slen >= 0 && slen <= buf.remaining()) { "invalid EXVD src length $slen" }
            val raw = ByteArray(slen)
            buf.get(raw)
            val nextSpec = VideoSpec(flags, fit, String(raw, StandardCharsets.UTF_8))
            val prevSpec = specs.put(nodeId, nextSpec)
            if (prevSpec == null) membershipChanged = true
            if (EXACT_VIDEO_CONTROLS_ENABLED) savedPositions.reconcileSpec(
                nodeId = nodeId,
                src = nextSpec.src,
                bundled = nextSpec.bundled,
                controls = nextSpec.controls,
                authoredPaused = nextSpec.paused,
                authoredMuted = nextSpec.muted,
            )
        }
        if (EXACT_NATIVE_VIEWS_ENABLED && membershipChanged && scene.trackNativeViews) {
            scene.nativeViewLayoutSeq++
        }
        rebuildAncestors()
    }

    private fun rebuildAncestors() {
        val next = computeVideoAncestors(scene, specs.keys)
        // Invalidate RenderNode caches on any ancestor entering or leaving the video ancestor set
        // so previously cached display lists never paint stale frames or skip punch-holes.
        for (aid in ancestors) {
            if (!next.contains(aid)) {
                scene.nodes[aid]?.renderDirty = true
            }
        }
        for (aid in next) {
            if (!ancestors.contains(aid)) {
                scene.nodes[aid]?.renderDirty = true
            }
        }
        ancestors.clear()
        ancestors.addAll(next)
    }

    fun sync() {
        if (destroyed) return
        if (specs.isEmpty() && bindings.isEmpty()) return
        val density = context.resources.displayMetrics.density
        val viewHeightDp = if (density > 0f) canvasView.height / density else 0f
        val live = HashSet<Int>(specs.size)

        val hiddenReorderRowId = if (EXACT_NATIVE_VIEWS_ENABLED) canvasView.hiddenReorderRowId() else 0
        var visibilityChanged = false
        paintOrder.clear()
        if (specs.isNotEmpty()) {
            collectVideoPaintOrder(scene, specs.keys, ancestors, paintOrder, hiddenReorderRowId)
        }

        for (id in paintOrder) {
            val spec = specs[id] ?: continue
            val node = scene.nodes[id] ?: continue
            val projection = projectVideoGeometry(
                scene = scene,
                node = node,
                hiddenReorderRowId = hiddenReorderRowId,
                transformFor = canvasView::gestureTransform,
            ) ?: continue

            if (scene.coveredByLaterSibling(
                    id,
                    projection.visLeft,
                    projection.visTop,
                    projection.visRight,
                    projection.visBottom,
                    canvasView::gestureTransform,
                    viewHeightDp,
                    strictOpaqueUnrounded = EXACT_NATIVE_VIEWS_ENABLED,
                    hiddenReorderRowId = hiddenReorderRowId,
                )
            ) {
                continue
            }

            live.add(id)
            ensureHardwareLayer()
            val existing = bindings[id]
            val isNew: Boolean
            val binding = if (existing != null && existing.generation == node.generation) {
                isNew = false
                existing
            } else {
                if (existing != null) {
                    savedPositions.remove(id)
                    retireBinding(existing, savePosition = false)
                    bindings.remove(id)
                }
                isNew = true
                visibilityChanged = true
                createBinding(id, node.generation).also { bindings[id] = it }
            }
            syncGeometry(
                binding = binding,
                projection = projection,
                node = node,
                density = density,
            )
            syncPlayback(binding, spec, forceRebuild = isNew)
            if (EXACT_VIDEO_CONTROLS_ENABLED) binding.controls?.setInteractive(isControlsInteractive(node))
        }

        val it = bindings.entries.iterator()
        while (it.hasNext()) {
            val entry = it.next()
            if (!live.contains(entry.key)) {
                val binding = entry.value
                val liveSpec = specs[entry.key]
                val liveNode = scene.nodes[entry.key]
                val retainPosition = liveSpec != null &&
                    liveNode != null &&
                    liveNode.generation == binding.generation &&
                    liveSpec.src == binding.spec.src &&
                    liveSpec.bundled == binding.spec.bundled
                retireBinding(binding, savePosition = retainPosition)
                visibilityChanged = true
                if (!retainPosition) {
                    savedPositions.remove(entry.key)
                }
                it.remove()
            }
        }
        savedPositions.retainWhere { nodeId, saved ->
            val liveSpec = specs[nodeId]
            val liveNode = scene.nodes[nodeId]
            liveSpec != null &&
                liveNode != null &&
                liveNode.generation == saved.generation &&
                liveSpec.src == saved.src &&
                liveSpec.bundled == saved.bundled
        }
        syncStackOrder(live)
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            val nextVisibleAnc = computeVideoAncestors(scene, bindings.keys)
            val prevVisibleAnc = visibleAncestors
            if (prevVisibleAnc == null || nextVisibleAnc != prevVisibleAnc) {
                if (prevVisibleAnc != null) {
                    for (aid in prevVisibleAnc) {
                        if (!nextVisibleAnc.contains(aid)) scene.nodes[aid]?.renderDirty = true
                    }
                }
                for (aid in nextVisibleAnc) {
                    if (prevVisibleAnc == null || !prevVisibleAnc.contains(aid)) {
                        scene.nodes[aid]?.renderDirty = true
                    }
                }
                visibleAncestors = nextVisibleAnc
            }
        }
        if (bindings.isEmpty()) releaseHardwareLayerIfHeld()
        if (EXACT_NATIVE_VIEWS_ENABLED && visibilityChanged) canvasView.invalidate()
    }

    private fun syncStackOrder(live: Set<Int>) {
        if (bindings.isEmpty()) return
        val desiredOrder = ArrayList<Int>(bindings.size)
        for (id in paintOrder) {
            if (live.contains(id) && bindings.containsKey(id)) {
                desiredOrder.add(id)
            }
        }
        if (desiredOrder.isEmpty()) return
        val zPlan = if (EXACT_NATIVE_VIEWS_ENABLED && scene.trackNativeViews) {
            scene.rootUnderlayStackZ()
        } else {
            computeVideoStackZ(desiredOrder)
        }
        for (id in desiredOrder) {
            val binding = bindings[id] ?: continue
            val view = binding.view
            val z = zPlan[id] ?: continue
            if (view.z != z) {
                view.z = z
            }
            if (EXACT_VIDEO_CONTROLS_ENABLED) binding.controls?.syncGeometry(view, binding.clipRect)
        }
    }

    fun onPause() {
        pausedByLifecycle = true
        for (b in bindings.values) {
            b.appliedLifecyclePaused = true
            try {
                if (b.prepared && b.player?.isPlaying == true) b.player?.pause()
            } catch (_: Throwable) {
            }
            b.controls?.onLifecyclePause()
        }
    }

    fun onResume() {
        pausedByLifecycle = false
        for (b in bindings.values) {
            if (b.appliedLifecyclePaused != pausedByLifecycle) {
                b.appliedLifecyclePaused = false
                applyPlayState(b, explicitResume = false)
            }
            b.controls?.onLifecycleResume()
        }
    }

    fun onDestroy() {
        destroyed = true
        if (EXACT_VIDEO_CONTROLS_ENABLED) scene.videoControls = null
        for (b in bindings.values) {
            retireBinding(b, savePosition = false)
        }
        bindings.clear()
        specs.clear()
        ancestors.clear()
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            visibleAncestors?.clear()
        }
        savedPositions.clear()
        releaseHardwareLayerIfHeld()
    }

    private fun releaseHardwareLayerIfHeld() {
        if (hardwareLayerInstalled) {
            hardwareLayerInstalled = false
            canvasView.releaseHardwareLayer()
        }
    }

    private fun ensureHardwareLayer() {
        if (!hardwareLayerInstalled) {
            hardwareLayerInstalled = true
            // Hardware offscreen layer (LAYER_TYPE_HARDWARE) allows PorterDuff.Mode.CLEAR punch-holes
            // on KIND_VIDEO so overlays painted after the video composite cleanly on top of TextureView.
            canvasView.acquireHardwareLayer()
        }
    }

    private fun createBinding(id: Int, generation: Int): VideoBinding {
        val tv = TextureView(context).apply {
            isClickable = false
            isFocusable = false
            isOpaque = false
        }
        val binding = VideoBinding(id, tv, generation)
        tv.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(st: SurfaceTexture, width: Int, height: Int) {
                binding.surfaceReady = true
                binding.surface?.release()
                binding.surface = Surface(st)
                if (!destroyed && bindings[id] === binding) {
                    rebuildPlayer(binding)
                }
            }

            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, width: Int, height: Int) {
                updateTransform(binding, width, height)
            }

            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                binding.surfaceReady = false
                val liveSpec = specs[id]
                val liveNode = scene.nodes[id]
                val retain = !destroyed &&
                    liveSpec != null &&
                    liveNode != null &&
                    liveNode.generation == binding.generation &&
                    liveSpec.src == binding.spec.src &&
                    liveSpec.bundled == binding.spec.bundled
                if (retain) {
                    capturePlaybackPosition(binding)
                }
                releasePlayer(binding)
                binding.surface?.release()
                binding.surface = null
                return true
            }

            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
        }
        // Insert behind canvasView so canvas overlays render above the playing video.
        val canvasIndex = rootLayout.indexOfChild(canvasView).coerceAtLeast(0)
        rootLayout.addView(tv, canvasIndex)
        return binding
    }

    private fun syncGeometry(
        binding: VideoBinding,
        projection: VideoProjection,
        node: SceneNode,
        density: Float,
    ) {
        val lPx = (projection.leftDp * density).roundToInt()
        val tPx = (projection.topDp * density).roundToInt()
        val wPx = (projection.widthDp * density).roundToInt().coerceAtLeast(1)
        val hPx = (projection.heightDp * density).roundToInt().coerceAtLeast(1)

        if (binding.leftPx != lPx || binding.topPx != tPx || binding.widthPx != wPx || binding.heightPx != hPx) {
            val sizeChanged = binding.widthPx != wPx || binding.heightPx != hPx
            binding.leftPx = lPx
            binding.topPx = tPx
            binding.widthPx = wPx
            binding.heightPx = hPx
            val lp = FrameLayout.LayoutParams(wPx, hPx)
            lp.leftMargin = lPx
            lp.topMargin = tPx
            binding.view.layoutParams = lp
            if (sizeChanged) {
                updateTransform(binding)
            }
        }

        // Clip TextureView in its own local coordinates so it never bleeds past enclosing
        // scroll/clip containers even while an ancestor applies scale or rotation.
        val needsClip = projection.localClipLeftDp > 0.5f ||
            projection.localClipTopDp > 0.5f ||
            projection.localClipRightDp < projection.widthDp - 0.5f ||
            projection.localClipBottomDp < projection.heightDp - 0.5f
        if (needsClip) {
            val cl = (projection.localClipLeftDp * density).roundToInt().coerceIn(0, wPx)
            val ct = (projection.localClipTopDp * density).roundToInt().coerceIn(0, hPx)
            val cr = (projection.localClipRightDp * density).roundToInt().coerceIn(cl, wPx)
            val cb = (projection.localClipBottomDp * density).roundToInt().coerceIn(ct, hPx)
            val prev = binding.clipRect
            if (prev == null || prev.left != cl || prev.top != ct || prev.right != cr || prev.bottom != cb) {
                val rect = Rect(cl, ct, cr, cb)
                binding.clipRect = rect
                binding.view.clipBounds = rect
            }
        } else if (binding.clipRect != null) {
            binding.clipRect = null
            binding.view.clipBounds = null
        }

        // Only apply a uniform ViewOutlineProvider when all four corners share the same radius;
        // asymmetric corners are clipped accurately by ExactCanvasView's PorterDuff.Mode.CLEAR path.
        val uniformCorner = abs(node.radiusTL - node.radiusTR) < 0.01f &&
            abs(node.radiusTR - node.radiusBR) < 0.01f &&
            abs(node.radiusBR - node.radiusBL) < 0.01f
        val radiusPx = if (uniformCorner) node.radiusTL * density else 0f
        if (binding.radiusPx != radiusPx) {
            binding.radiusPx = radiusPx
            if (radiusPx > 0.5f) {
                binding.view.outlineProvider = object : ViewOutlineProvider() {
                    override fun getOutline(view: View, outline: Outline) {
                        outline.setRoundRect(0, 0, view.width, view.height, radiusPx)
                    }
                }
                binding.view.clipToOutline = true
            } else {
                binding.view.clipToOutline = false
                binding.view.outlineProvider = ViewOutlineProvider.BACKGROUND
            }
        }

        if (binding.alpha != projection.alpha) {
            binding.alpha = projection.alpha
            binding.view.alpha = projection.alpha
        }
        if (binding.scale != projection.scale) {
            binding.scale = projection.scale
            binding.view.scaleX = projection.scale
            binding.view.scaleY = projection.scale
        }
        if (binding.rotation != projection.rotationDeg) {
            binding.rotation = projection.rotationDeg
            binding.view.rotation = projection.rotationDeg
        }
    }

    private fun effectivePaused(binding: VideoBinding): Boolean =
        binding.userPausedOverride ?: binding.spec.paused

    private fun effectiveMuted(binding: VideoBinding): Boolean =
        binding.userMutedOverride ?: binding.spec.muted

    private inline fun <T> withPreparedPlayer(binding: VideoBinding, fallback: T, read: (MediaPlayer) -> T): T {
        val mp = binding.player ?: return fallback
        if (!binding.prepared) return fallback
        return try {
            read(mp)
        } catch (_: Throwable) {
            fallback
        }
    }

    private fun handleControlTogglePlayPause(binding: VideoBinding) {
        if (destroyed || bindings[binding.nodeId] !== binding) return
        val mp = binding.player
        if (mp == null || !binding.prepared) return
        try {
            if (mp.isPlaying) {
                binding.userPausedOverride = true
                mp.pause()
            } else {
                binding.userPausedOverride = false
                if (binding.completed) {
                    binding.completed = false
                    mp.seekTo(0)
                }
                if (!pausedByLifecycle) mp.start()
            }
        } catch (_: Throwable) {
        }
    }

    private fun handleControlSeekTo(binding: VideoBinding, targetMs: Int) {
        if (destroyed || bindings[binding.nodeId] !== binding) return
        withPreparedPlayer(binding, Unit) { mp ->
            val dur = mp.duration
            val clamped = if (dur > 0) targetMs.coerceIn(0, dur) else targetMs.coerceAtLeast(0)
            if (dur > 0 && clamped < dur) binding.completed = false
            mp.seekTo(clamped)
        }
    }

    private fun handleControlToggleMute(binding: VideoBinding) {
        if (destroyed || bindings[binding.nodeId] !== binding) return
        val nextMuted = !effectiveMuted(binding)
        binding.userMutedOverride = nextMuted
        withPreparedPlayer(binding, Unit) { mp ->
            val vol = if (nextMuted) 0f else 1f
            mp.setVolume(vol, vol)
        }
    }

    private fun syncControlsAttachment(binding: VideoBinding, spec: VideoSpec) {
        if (spec.controls) {
            if (binding.controls == null) {
                binding.controls = ExactVideoControls(
                    context = context,
                    rootLayout = rootLayout,
                    scene = scene,
                    nodeId = binding.nodeId,
                    canvasView = canvasView,
                    onTogglePlayPause = { handleControlTogglePlayPause(binding) },
                    onSeekTo = { targetMs -> handleControlSeekTo(binding, targetMs) },
                    onToggleMute = { handleControlToggleMute(binding) },
                    readPlaying = { withPreparedPlayer<Boolean?>(binding, null) { it.isPlaying } },
                    readMuted = { effectiveMuted(binding) },
                    readCompleted = { binding.completed },
                    readPositionMs = { withPreparedPlayer(binding, 0) { it.currentPosition.coerceAtLeast(0) } },
                    readDurationMs = { withPreparedPlayer(binding, 0) { it.duration.coerceAtLeast(0) } },
                )
            }
        } else if (binding.controls != null) {
            binding.controls?.detach()
            binding.controls = null
            val hadUserOverride = binding.userPausedOverride != null || binding.userMutedOverride != null
            binding.userPausedOverride = null
            binding.userMutedOverride = null
            if (hadUserOverride) binding.hasAppliedPlayback = false
        }
    }

    private fun syncPlayback(binding: VideoBinding, spec: VideoSpec, forceRebuild: Boolean) {
        val prev = binding.spec
        // A new binding has an empty source even when the same video is returning from offscreen.
        val srcChanged = !forceRebuild && (prev.src != spec.src || prev.bundled != spec.bundled)
        val explicitResume = prev.paused && !spec.paused
        binding.spec = spec
        if (srcChanged) savedPositions.remove(binding.nodeId)
        if (EXACT_VIDEO_CONTROLS_ENABLED && prev !== spec) {
            if (forceRebuild && spec.controls) {
                val saved = savedPositions.peek(binding.nodeId, binding.generation, spec.src, spec.bundled)
                binding.userPausedOverride = saved?.userPausedOverride
                binding.userMutedOverride = saved?.userMutedOverride
            } else {
                if (srcChanged || prev.paused != spec.paused) binding.userPausedOverride = null
                if (srcChanged || prev.muted != spec.muted) binding.userMutedOverride = null
            }
            if (srcChanged) {
                binding.controls?.detach()
                binding.controls = null
            }
            syncControlsAttachment(binding, spec)
        }
        if (prev.fit != spec.fit) updateTransform(binding)
        if (forceRebuild || srcChanged) {
            if (binding.surfaceReady) {
                rebuildPlayer(binding)
            }
            return
        }
        // Do not call MediaPlayer setters while prepareAsync() is in flight (illegal in Preparing).
        if (!binding.prepared) {
            if (EXACT_VIDEO_CONTROLS_ENABLED && prev.muted != spec.muted) binding.controls?.syncState()
            return
        }
        val mp = binding.player ?: return
        val loopChanged = !binding.hasAppliedPlayback || binding.appliedLoop != spec.loop
        val mutedChanged = !binding.hasAppliedPlayback || binding.appliedMuted != spec.muted
        val pausedChanged = !binding.hasAppliedPlayback ||
            binding.appliedPaused != spec.paused ||
            binding.appliedLifecyclePaused != pausedByLifecycle
        if (!loopChanged && !mutedChanged && !pausedChanged) return

        try {
            if (loopChanged) {
                mp.isLooping = spec.loop
                binding.appliedLoop = spec.loop
                if (spec.loop) binding.completed = false
            }
            if (mutedChanged) {
                val vol = if (effectiveMuted(binding)) 0f else 1f
                mp.setVolume(vol, vol)
                binding.appliedMuted = spec.muted
            }
            if (pausedChanged || (loopChanged && spec.loop)) {
                binding.appliedPaused = spec.paused
                binding.appliedLifecyclePaused = pausedByLifecycle
                applyPlayState(binding, explicitResume = explicitResume)
            }
            binding.hasAppliedPlayback = true
            binding.controls?.syncState()
        } catch (_: Throwable) {
        }
    }

    private fun applyPlayState(binding: VideoBinding, explicitResume: Boolean) {
        val mp = binding.player ?: return
        if (!binding.prepared) return
        try {
            if (pausedByLifecycle || effectivePaused(binding)) {
                if (mp.isPlaying) mp.pause()
            } else if (!binding.completed || binding.spec.loop || explicitResume) {
                if (binding.completed) {
                    binding.completed = false
                    mp.seekTo(0)
                }
                if (!mp.isPlaying) mp.start()
            }
        } catch (_: Throwable) {
        }
    }

    private fun capturePlaybackPosition(binding: VideoBinding) {
        val spec = binding.spec
        if (spec.src.isEmpty()) return
        val mp = binding.player
        val posMs: Int
        val completed: Boolean
        if (mp != null && binding.prepared) {
            posMs = try {
                val position = mp.currentPosition.coerceAtLeast(0)
                if (EXACT_VIDEO_CONTROLS_ENABLED && binding.completed && position == 0) {
                    mp.duration.coerceAtLeast(0)
                } else {
                    position
                }
            } catch (_: Throwable) {
                return
            }
            completed = binding.completed
        } else if (EXACT_VIDEO_CONTROLS_ENABLED && (binding.userPausedOverride != null || binding.userMutedOverride != null)) {
            val existing = savedPositions.peek(binding.nodeId, binding.generation, spec.src, spec.bundled)
            posMs = existing?.positionMs ?: 0
            completed = existing?.completed ?: binding.completed
        } else {
            return
        }
        if (!EXACT_VIDEO_CONTROLS_ENABLED) {
            savedPositions.save(binding.nodeId, binding.generation, spec.src, spec.bundled, posMs, completed)
            return
        }
        savedPositions.save(
            nodeId = binding.nodeId,
            generation = binding.generation,
            src = spec.src,
            bundled = spec.bundled,
            positionMs = posMs,
            completed = completed,
            controls = spec.controls,
            userPausedOverride = if (spec.controls) binding.userPausedOverride else null,
            userMutedOverride = if (spec.controls) binding.userMutedOverride else null,
            authoredPaused = spec.paused,
            authoredMuted = spec.muted,
            current = specs[binding.nodeId],
        )
    }

    private fun consumeSavedPosition(binding: VideoBinding): SavedPlaybackPosition? {
        val spec = binding.spec
        return savedPositions.consume(binding.nodeId, binding.generation, spec.src, spec.bundled)
    }

    private fun rebuildPlayer(binding: VideoBinding) {
        releasePlayer(binding)
        val spec = binding.spec
        val surface = binding.surface ?: return
        if (spec.src.isEmpty()) return

        val mp = MediaPlayer()
        try {
            mp.setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build(),
            )
            if (spec.bundled) {
                val assetPath = normalizeBundledAssetPath(spec.src) ?: run {
                    mp.release()
                    return
                }
                context.assets.openFd(assetPath).use { afd ->
                    mp.setDataSource(afd.fileDescriptor, afd.startOffset, afd.length)
                }
            } else {
                val uri = resolveRemoteUri(spec.src) ?: run {
                    mp.release()
                    return
                }
                mp.setDataSource(context, uri)
            }
            mp.setSurface(surface)
            mp.setOnVideoSizeChangedListener { _, w, h ->
                binding.videoWidth = w
                binding.videoHeight = h
                updateTransform(binding)
            }
            mp.setOnCompletionListener { player ->
                if (binding.player !== player || destroyed) return@setOnCompletionListener
                if (!binding.spec.loop) {
                    binding.completed = true
                    binding.userPausedOverride = null
                    binding.controls?.onPlaybackCompleted()
                }
            }
            mp.setOnPreparedListener { player ->
                if (binding.player !== player || destroyed) return@setOnPreparedListener
                binding.prepared = true
                binding.completed = false
                binding.videoWidth = player.videoWidth
                binding.videoHeight = player.videoHeight
                updateTransform(binding)
                try {
                    val cur = binding.spec
                    val saved = consumeSavedPosition(binding)
                    val durationMs = try {
                        player.duration
                    } catch (_: Throwable) {
                        -1
                    }
                    val plan = planPreparedPlayback(
                        paused = pausedByLifecycle || effectivePaused(binding),
                        loop = cur.loop,
                        savedPositionMs = saved?.positionMs,
                        savedCompleted = saved?.completed ?: false,
                        durationMs = durationMs,
                    )
                    player.isLooping = cur.loop
                    val vol = if (effectiveMuted(binding)) 0f else 1f
                    player.setVolume(vol, vol)
                    binding.appliedLoop = cur.loop
                    binding.appliedMuted = cur.muted
                    binding.appliedPaused = cur.paused
                    binding.appliedLifecyclePaused = pausedByLifecycle
                    binding.hasAppliedPlayback = true
                    binding.completed = plan.completed
                    if (plan.seekToMs != null) {
                        player.seekTo(plan.seekToMs)
                    }
                    if (plan.shouldStart && !player.isPlaying) {
                        player.start()
                    }
                    binding.controls?.syncState()
                } catch (_: Throwable) {
                }
            }
            mp.setOnErrorListener { player, what, extra ->
                android.util.Log.w("Exact", formatVideoErrorLog(binding.nodeId, what, extra, spec.bundled))
                if (binding.player === player) {
                    releasePlayer(binding)
                }
                true
            }
            binding.player = mp
            mp.prepareAsync()
        } catch (e: Throwable) {
            android.util.Log.w("Exact", formatVideoSetupErrorLog(binding.nodeId, spec.bundled, e))
            if (binding.player === mp) {
                releasePlayer(binding)
            } else {
                try {
                    mp.release()
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun resolveRemoteUri(raw: String): Uri? {
        val rewritten = address(raw).trim()
        if (rewritten.isEmpty()) return null
        val uri = Uri.parse(rewritten)
        val scheme = uri.scheme?.lowercase() ?: return null
        if (scheme != "https" && scheme != "http") return null
        if (uri.host.isNullOrEmpty()) return null
        return uri
    }

    private fun updateTransform(binding: VideoBinding, measuredW: Int = 0, measuredH: Int = 0) {
        val vw = binding.videoWidth.toFloat()
        val vh = binding.videoHeight.toFloat()
        val tw = (if (measuredW > 0) measuredW else binding.view.width.takeIf { it > 0 } ?: binding.widthPx).toFloat()
        val th = (if (measuredH > 0) measuredH else binding.view.height.takeIf { it > 0 } ?: binding.heightPx).toFloat()
        if (vw <= 0f || vh <= 0f || tw <= 0f || th <= 0f) return

        val matrix = Matrix()
        val sx: Float
        val sy: Float
        // Wire fit matches `SceneVideoMedia.fit`: 0 = platform default (contain),
        // 1 = fill, 2 = contain, 3 = cover, 4 = none, 5 = scale-down.
        when (binding.spec.fit) {
            1 -> {
                sx = 1f
                sy = 1f
            }
            3 -> {
                val scale = max(tw / vw, th / vh)
                sx = (vw * scale) / tw
                sy = (vh * scale) / th
            }
            4 -> {
                sx = vw / tw
                sy = vh / th
            }
            5 -> {
                val scale = min(1f, min(tw / vw, th / vh))
                sx = (vw * scale) / tw
                sy = (vh * scale) / th
            }
            else -> {
                val scale = min(tw / vw, th / vh)
                sx = (vw * scale) / tw
                sy = (vh * scale) / th
            }
        }
        matrix.setScale(sx, sy, tw * 0.5f, th * 0.5f)
        binding.view.setTransform(matrix)
    }

    private fun releasePlayer(binding: VideoBinding) {
        binding.prepared = false
        binding.completed = false
        binding.hasAppliedPlayback = false
        val mp = binding.player ?: return
        binding.player = null
        try {
            mp.setOnPreparedListener(null)
            mp.setOnVideoSizeChangedListener(null)
            mp.setOnCompletionListener(null)
            mp.setOnErrorListener(null)
            mp.setSurface(null)
            mp.release()
        } catch (_: Throwable) {
        }
        binding.controls?.syncState()
    }

    private fun retireBinding(binding: VideoBinding, savePosition: Boolean) {
        if (savePosition) {
            capturePlaybackPosition(binding)
        }
        binding.controls?.detach()
        binding.controls = null
        releasePlayer(binding)
        binding.view.surfaceTextureListener = null
        binding.surface?.release()
        binding.surface = null
        rootLayout.removeView(binding.view)
    }

    internal data class PreparedPlaybackPlan(
        val seekToMs: Int?,
        val shouldStart: Boolean,
        val completed: Boolean,
    )

    internal class SavedPlaybackPosition(
        val generation: Int,
        val src: String,
        val bundled: Boolean,
        val positionMs: Int,
        val completed: Boolean,
        var userPausedOverride: Boolean? = null,
        var userMutedOverride: Boolean? = null,
        var authoredPaused: Boolean = true,
        var authoredMuted: Boolean = false,
    )

    internal class VideoPositionStore {
        private val positions = HashMap<Int, SavedPlaybackPosition>(4)

        fun save(
            nodeId: Int,
            generation: Int,
            src: String,
            bundled: Boolean,
            positionMs: Int,
            completed: Boolean,
            controls: Boolean = false,
            userPausedOverride: Boolean? = null,
            userMutedOverride: Boolean? = null,
            authoredPaused: Boolean = true,
            authoredMuted: Boolean = false,
            current: VideoSpec? = null,
        ) {
            if (src.isEmpty()) return
            // The same delta can change playback and take the view off screen.
            // In that case the binding still has the previous authored values.
            val keep = controls && current?.controls != false
            val paused = current?.paused ?: authoredPaused
            val muted = current?.muted ?: authoredMuted
            positions[nodeId] = SavedPlaybackPosition(
                generation = generation,
                src = src,
                bundled = bundled,
                positionMs = positionMs.coerceAtLeast(0),
                completed = completed,
                userPausedOverride = if (keep && paused == authoredPaused) userPausedOverride else null,
                userMutedOverride = if (keep && muted == authoredMuted) userMutedOverride else null,
                authoredPaused = paused,
                authoredMuted = muted,
            )
        }

        fun peek(nodeId: Int, generation: Int, src: String, bundled: Boolean): SavedPlaybackPosition? {
            val saved = positions[nodeId] ?: return null
            if (saved.generation != generation || saved.src != src || saved.bundled != bundled) {
                positions.remove(nodeId)
                return null
            }
            return saved
        }

        fun reconcileSpec(
            nodeId: Int,
            src: String,
            bundled: Boolean,
            controls: Boolean,
            authoredPaused: Boolean,
            authoredMuted: Boolean,
        ) {
            val saved = positions[nodeId] ?: return
            if (saved.src != src || saved.bundled != bundled) {
                positions.remove(nodeId)
                return
            }
            if (!controls || saved.authoredPaused != authoredPaused) saved.userPausedOverride = null
            if (!controls || saved.authoredMuted != authoredMuted) saved.userMutedOverride = null
            saved.authoredPaused = authoredPaused
            saved.authoredMuted = authoredMuted
        }

        fun consume(nodeId: Int, generation: Int, src: String, bundled: Boolean): SavedPlaybackPosition? {
            val saved = peek(nodeId, generation, src, bundled) ?: return null
            positions.remove(nodeId)
            return saved
        }

        fun retainWhere(predicate: (Int, SavedPlaybackPosition) -> Boolean) {
            val it = positions.entries.iterator()
            while (it.hasNext()) {
                val e = it.next()
                if (!predicate(e.key, e.value)) it.remove()
            }
        }

        fun remove(nodeId: Int) {
            positions.remove(nodeId)
        }

        fun clear() {
            positions.clear()
        }

        fun size(): Int = positions.size
    }

    internal companion object {
        const val VIDEO_TAIL_MAGIC: Int = 0x45585644
        const val FLAG_CONTROLS: Int = 1 shl 5

        fun isControlsInteractive(node: SceneNode): Boolean =
            !node.inert && !node.isDisabled && !node.isPointerNone

        /**
         * Assign strictly increasing negative `View.z` values in paint order so visible video
         * `TextureView`s reorder without `removeViewAt`/`addView` detaching surfaces while
         * staying behind `ExactCanvasView` (`z = 0f`).
         */
        fun computeVideoStackZ(orderedLiveIds: List<Int>): Map<Int, Float> {
            val count = orderedLiveIds.size
            if (count == 0) return emptyMap()
            val out = LinkedHashMap<Int, Float>(count)
            for (i in 0 until count) {
                out[orderedLiveIds[i]] = -(count - i).toFloat()
            }
            return out
        }

        /** Privacy-safe log formatter for playback errors: omits raw URLs and query tokens. */
        fun formatVideoErrorLog(nodeId: Int, what: Int, extra: Int, bundled: Boolean): String {
            val sourceKind = if (bundled) "bundled" else "remote"
            return "video playback error node=$nodeId source=$sourceKind what=$what extra=$extra"
        }

        /** Privacy-safe log formatter for player setup failures: omits raw URLs and exception messages. */
        fun formatVideoSetupErrorLog(nodeId: Int, bundled: Boolean, err: Throwable): String {
            val sourceKind = if (bundled) "bundled" else "remote"
            val kind = err.javaClass.simpleName.ifEmpty { "Throwable" }
            return "video setup failed node=$nodeId source=$sourceKind error=$kind"
        }

        /**
         * Punch `PorterDuff.Mode.CLEAR` holes for visible descendant videos into the enclosing
         * canvas BEFORE opening a translucent ancestor's `saveLayerAlpha`. Inside the alpha layer
         * the video still clears ancestor backgrounds painted before it, while siblings painted
         * after the video composite cleanly over the cleared hole on restore.
         */
        fun punchVideoDescendants(
            canvas: Canvas,
            scene: SceneState,
            container: SceneNode,
            wPx: Float,
            hPx: Float,
            density: Float,
            viewHeightPx: Float,
            hiddenReorderRowId: Int,
            transformFor: (Int) -> GestureController.TransformState?,
            ancestorCheck: (Int) -> Boolean,
            punchLeaf: (Canvas, SceneNode, Float, Float) -> Unit,
            depth: Int = 0,
            isVisible: (Int) -> Boolean = { true },
        ) {
            if (depth >= MAX_SCENE_DEPTH || container.children.isEmpty()) return
            val scSave = canvas.save()
            if (container.isScrollable) {
                canvas.clipRect(0f, 0f, wPx, hPx)
                canvas.translate(
                    -(container.scrollX * density).roundToInt().toFloat(),
                    -(container.scrollY * density).roundToInt().toFloat(),
                )
            } else if (container.clipEnabled) {
                canvas.clipRect(
                    container.clipX * density,
                    container.clipY * density,
                    (container.clipX + container.clipW) * density,
                    (container.clipY + container.clipH) * density,
                )
            }
            for (cid in container.children) {
                val child = scene.nodes[cid] ?: continue
                if (child.isCovered || child.isDialogRoot || child.opacity <= 0f || child.id == hiddenReorderRowId) continue
                val isVideo = child.kind == KIND_VIDEO
                val isAncestor = ancestorCheck(child.id)
                if (!isVideo && !isAncestor) continue
                val cgt = transformFor(child.id)
                if (cgt != null && cgt.opacity <= 0f) continue
                val colEntry = scene.columnOf(child.id)
                val cxPx = (child.shownX + scene.transforms.dx(child) + (colEntry?.colX ?: 0f)) * density
                val cyPx = (child.shownY + scene.transforms.dy(child)) * density
                val cwPx = child.shownWidth * density
                val cEffH = cgt.heightOr(child.shownHeight)
                val chPx = cEffH * density
                val cSave = canvas.save()
                if (cgt != null && cgt.hasNonIdentity()) {
                    canvas.translate(cxPx + cgt.tx * density, cyPx + cgt.ty * density)
                    if (cgt.rotateDeg != 0f) canvas.rotate(cgt.rotateDeg, cwPx * 0.5f, chPx * 0.5f)
                    if (cgt.scale != 1f) canvas.scale(cgt.scale, cgt.scale, cwPx * 0.5f, chPx * 0.5f)
                } else {
                    canvas.translate(cxPx, cyPx)
                }
                if (colEntry != null && colEntry.colW > 0f) {
                    canvas.clipRect(0f, 0f, colEntry.colW * density, chPx.coerceAtLeast(viewHeightPx))
                }
                if (isVideo && isVisible(child.id)) punchLeaf(canvas, child, cwPx, chPx)
                if (isAncestor) {
                    punchVideoDescendants(
                        canvas,
                        scene,
                        child,
                        cwPx,
                        chPx,
                        density,
                        viewHeightPx,
                        hiddenReorderRowId,
                        transformFor,
                        ancestorCheck,
                        punchLeaf,
                        depth + 1,
                        isVisible,
                    )
                }
                canvas.restoreToCount(cSave)
            }
            canvas.restoreToCount(scSave)
        }

        fun computeVideoAncestors(scene: SceneState, videoIds: Set<Int>): HashSet<Int> {
            val next = HashSet<Int>(videoIds.size.coerceAtLeast(4) * 4)
            for (vid in videoIds) {
                var cur = scene.nodes[vid]?.parentId ?: 0
                var depth = 0
                while (cur != 0 && depth < MAX_SCENE_DEPTH) {
                    if (!next.add(cur)) break
                    cur = scene.nodes[cur]?.parentId ?: 0
                    depth++
                }
            }
            return next
        }

        /**
         * Collect video nodes in canvas paint order while pruning any subtree that neither is
         * a video nor appears in `ancestors`. Returns the number of scene nodes visited.
         */
        fun collectVideoPaintOrder(
            scene: SceneState,
            videoIds: Set<Int>,
            ancestors: Set<Int>,
            out: MutableList<Int>,
            hiddenReorderRowId: Int = 0,
        ): Int {
            if (videoIds.isEmpty()) return 0
            var stackIds = IntArray(64)
            var stackDepths = IntArray(64)
            var sp = 0
            fun push(id: Int, depth: Int) {
                if (sp == stackIds.size) {
                    stackIds = stackIds.copyOf(stackIds.size * 2)
                    stackDepths = stackDepths.copyOf(stackDepths.size * 2)
                }
                stackIds[sp] = id
                stackDepths[sp] = depth
                sp++
            }
            for (i in scene.roots.size - 1 downTo 0) {
                val rootId = scene.roots[i]
                if (!videoIds.contains(rootId) && !ancestors.contains(rootId)) continue
                push(rootId, 0)
            }
            var visited = 0
            while (sp > 0) {
                sp--
                val id = stackIds[sp]
                val depth = stackDepths[sp]
                if (depth >= MAX_SCENE_DEPTH) continue
                val node = scene.nodes[id] ?: continue
                visited++
                if (node.isCovered || node.isDialogRoot || node.opacity <= 0f || (hiddenReorderRowId != 0 && id == hiddenReorderRowId)) continue
                if (node.kind == KIND_VIDEO && videoIds.contains(id)) {
                    out.add(id)
                }
                if (ancestors.contains(id) && node.children.isNotEmpty() && depth + 1 < MAX_SCENE_DEPTH) {
                    val children = node.children
                    for (i in children.size - 1 downTo 0) {
                        val cid = children[i]
                        if (!videoIds.contains(cid) && !ancestors.contains(cid)) continue
                        push(cid, depth + 1)
                    }
                }
            }
            return visited
        }

        fun projectVideoGeometry(
            scene: SceneState,
            node: SceneNode,
            hiddenReorderRowId: Int = 0,
            transformFor: (Int) -> GestureController.TransformState? = { null },
        ): VideoProjection? = projectVideoGeometryImpl(scene, node, hiddenReorderRowId, transformFor)

        fun planPreparedPlayback(
            paused: Boolean,
            loop: Boolean,
            savedPositionMs: Int?,
            savedCompleted: Boolean,
            durationMs: Int,
        ): PreparedPlaybackPlan {
            val clampedSaved = savedPositionMs?.let { raw ->
                val nonNeg = raw.coerceAtLeast(0)
                if (durationMs > 0) nonNeg.coerceAtMost(durationMs) else nonNeg
            }
            if (paused) {
                return PreparedPlaybackPlan(
                    seekToMs = clampedSaved ?: 0,
                    shouldStart = false,
                    completed = savedCompleted && !loop,
                )
            }
            if (savedCompleted && !loop) {
                return PreparedPlaybackPlan(
                    seekToMs = clampedSaved,
                    shouldStart = false,
                    completed = true,
                )
            }
            return PreparedPlaybackPlan(
                seekToMs = clampedSaved?.takeIf { it > 0 },
                shouldStart = true,
                completed = false,
            )
        }

        fun normalizeBundledAssetPath(raw: String): String? {
            var rel = raw.trim()
            while (rel.startsWith("./")) rel = rel.substring(2)
            while (rel.startsWith("/")) rel = rel.substring(1)
            if (rel.startsWith("assets/")) rel = rel.substring("assets/".length)
            if (rel.isEmpty() || rel.contains('\\')) return null
            val parts = rel.split('/')
            for (seg in parts) {
                if (seg.isEmpty() || seg == "." || seg == ".." || seg.startsWith('.')) return null
            }
            val lower = rel.lowercase()
            if (!lower.endsWith(".mp4") && !lower.endsWith(".m4v")) return null
            return "app_assets/$rel"
        }
    }
}
