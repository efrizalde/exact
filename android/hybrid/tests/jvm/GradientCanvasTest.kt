package exact.android

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs

private fun requireTrue(cond: Boolean, msg: () -> String) {
    if (!cond) throw AssertionError(msg())
}

private fun requireEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) throw AssertionError("$label: expected <$expected>, got <$actual>")
}

private fun requireChannelNear(expected: Int, actual: Int, tol: Int, label: String) {
    val ea = (expected ushr 24) and 0xFF
    val er = (expected ushr 16) and 0xFF
    val eg = (expected ushr 8) and 0xFF
    val eb = expected and 0xFF
    val aa = (actual ushr 24) and 0xFF
    val ar = (actual ushr 16) and 0xFF
    val ag = (actual ushr 8) and 0xFF
    val ab = actual and 0xFF
    if (abs(ea - aa) > tol || abs(er - ar) > tol || abs(eg - ag) > tol || abs(eb - ab) > tol) {
        throw AssertionError(
            "$label: expected #${expected.toUInt().toString(16).padStart(8, '0')} " +
                "got #${actual.toUInt().toString(16).padStart(8, '0')} (tol=$tol)",
        )
    }
}

private class TestGradientRow(
    val id: Int,
    val sx: Float,
    val sy: Float,
    val ex: Float,
    val ey: Float,
    val stops: List<Pair<Float, Int>>,
)

private class TestBoxSpec(
    val id: Int,
    val w: Float,
    val h: Float,
    val bgColor: Int = 0,
    val rTL: Float = 0f,
    val rTR: Float = 0f,
    val rBR: Float = 0f,
    val rBL: Float = 0f,
)

private fun writeLeInt(out: ByteArrayOutputStream, v: Int) {
    out.write(v and 0xFF)
    out.write((v ushr 8) and 0xFF)
    out.write((v ushr 16) and 0xFF)
    out.write((v ushr 24) and 0xFF)
}

private fun writeLeLong(out: ByteArrayOutputStream, v: Long) {
    writeLeInt(out, v.toInt())
    writeLeInt(out, (v ushr 32).toInt())
}

private fun writeLeFloat(out: ByteArrayOutputStream, v: Float) {
    writeLeInt(out, java.lang.Float.floatToRawIntBits(v))
}

private fun encodeExgrTail(
    whole: Boolean,
    removals: IntArray = IntArray(0),
    upserts: List<TestGradientRow> = emptyList(),
): ByteArray {
    val out = ByteArrayOutputStream()
    writeLeInt(out, 0x45584752) // "EXGR"
    out.write(if (whole) 1 else 0)
    writeLeInt(out, removals.size)
    for (id in removals) writeLeInt(out, id)
    writeLeInt(out, upserts.size)
    for (row in upserts) {
        writeLeInt(out, row.id)
        writeLeFloat(out, row.sx)
        writeLeFloat(out, row.sy)
        writeLeFloat(out, row.ex)
        writeLeFloat(out, row.ey)
        out.write(row.stops.size and 0xFF)
        for ((at, argb) in row.stops) {
            writeLeFloat(out, at)
            writeLeInt(out, argb)
        }
    }
    return out.toByteArray()
}

private fun buildDeltaFrame(
    revision: Long,
    whole: Boolean,
    roots: IntArray,
    boxes: List<TestBoxSpec>,
    removed: IntArray = IntArray(0),
    tail: ByteArray = ByteArray(0),
): ByteArray {
    val out = ByteArrayOutputStream()
    writeLeLong(out, revision)
    writeLeInt(out, 1) // generation
    out.write(if (whole) 1 else 0)
    writeLeInt(out, roots.size)
    for (r in roots) writeLeInt(out, r)
    writeLeInt(out, removed.size)
    for (r in removed) writeLeInt(out, r)
    writeLeInt(out, 0) // renewed
    writeLeInt(out, boxes.size)
    for (b in boxes) {
        writeLeInt(out, b.id)
        out.write(MASK_GEOM or MASK_PAINT)
        // MASK_GEOM
        writeLeInt(out, 1) // gen
        out.write(KIND_BOX)
        out.write(ROLE_NONE)
        writeLeInt(out, 0) // flags
        writeLeInt(out, 0) // parentId
        writeLeFloat(out, 0f)
        writeLeFloat(out, 0f)
        writeLeFloat(out, b.w)
        writeLeFloat(out, b.h)
        out.write(0) // inert
        // MASK_PAINT
        writeLeInt(out, b.bgColor)
        repeat(4) { writeLeFloat(out, 0f) } // border widths
        repeat(4) { writeLeInt(out, 0) } // border colors
        writeLeFloat(out, b.rTL)
        writeLeFloat(out, b.rTR)
        writeLeFloat(out, b.rBR)
        writeLeFloat(out, b.rBL)
    }
    // gestures, removedGestures, gestureStyles, reorders
    repeat(4) { writeLeInt(out, 0) }
    out.write(tail)
    return out.toByteArray()
}

/**
 * Deterministic JVM test suite for Android hybrid CSS linear gradients (`EXGR`):
 * 1. Linear directions (`to bottom`, `to right`, `135deg`) and multi-stop positions.
 * 2. Translucent gradient compositing over solid `background-color` + opaque vs translucent occlusion.
 * 3. Light/dark theme updates dirtying cached RenderNodes and updating pixels.
 * 4. Uniform (`drawRoundRect`) and non-uniform (`drawPath`) `border-radius` clipping.
 * 5. Zero per-frame `LinearGradient` `Shader` allocation when size/spec are unchanged, and clean
 *    reallocation on resize or stop change.
 * 6. Incremental `none` removal, node removal cleanup, and fail-closed rejection of malformed `EXGR`.
 */
object GradientCanvasTest {
    private val primitives = CanvasPrimitives(
        1f, TextMeasurer(1f), ExactVectorRenderer(Resources.getSystem().assets), ExactThemeState(),
    )

    private fun renderBox(scene: SceneState, id: Int): Bitmap {
        val node = scene.nodes.getValue(id)
        val bmp = Bitmap.createBitmap(node.width.toInt(), node.height.toInt(), Bitmap.Config.ARGB_8888)
        if (!primitives.isInvisibleLeaf(node, scene)) {
            val hasRadius = node.radiusTL > 0f || node.radiusTR > 0f || node.radiusBR > 0f || node.radiusBL > 0f
            primitives.drawBackground(Canvas(bmp), scene, node, node.width, node.height, hasRadius)
        }
        return bmp
    }

    @JvmStatic
    fun main(args: Array<String>) {
        testLinearDirectionsAndMultiStops()
        testTranslucentCompositeAndOcclusion()
        testLightDarkThemeUpdate()
        testBorderRadiusClipping()
        testZeroPerFrameShaderAllocation()
        testRemovalsAndMalformedExgrFailClosed()
        println("GradientCanvasTest: all 6 suites passed")
    }

    private fun testLinearDirectionsAndMultiStops() {
        val scene = SceneState()
        val tail = encodeExgrTail(
            whole = true,
            upserts = listOf(
                // 1: to bottom (red -> blue)
                TestGradientRow(1, 0.5f, 0f, 0.5f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt())),
                // 2: to right (red 0% -> green 50% -> blue 100%)
                TestGradientRow(
                    2,
                    0f,
                    0.5f,
                    1f,
                    0.5f,
                    listOf(0f to 0xFFFF0000.toInt(), 0.5f to 0xFF00FF00.toInt(), 1f to 0xFF0000FF.toInt()),
                ),
                // 3: 135deg diagonal (black -> white)
                TestGradientRow(3, 0f, 0f, 1f, 1f, listOf(0f to 0xFF000000.toInt(), 1f to 0xFFFFFFFF.toInt())),
            ),
        )
        val delta = buildDeltaFrame(
            revision = 1L,
            whole = true,
            roots = intArrayOf(1, 2, 3),
            boxes = listOf(TestBoxSpec(1, 100f, 100f), TestBoxSpec(2, 100f, 100f), TestBoxSpec(3, 100f, 100f)),
            tail = tail,
        )
        scene.applyDelta(delta)

        requireTrue(scene.gradients.hasGradient(1)) { "node 1 must carry gradient" }
        requireTrue(scene.gradients.isOpaque(1)) { "node 1 opaque gradient must report isOpaque=true" }

        val bmpDown = renderBox(scene, 1)
        requireChannelNear(0xFFFF0000.toInt(), bmpDown.getPixel(50, 0), 4, "to bottom top")
        requireChannelNear(0xFF800080.toInt(), bmpDown.getPixel(50, 50), 4, "to bottom mid")
        requireChannelNear(0xFF0000FF.toInt(), bmpDown.getPixel(50, 99), 4, "to bottom bottom")

        val bmpRight = renderBox(scene, 2)
        requireChannelNear(0xFFFF0000.toInt(), bmpRight.getPixel(0, 50), 4, "to right left")
        requireChannelNear(0xFF00FF00.toInt(), bmpRight.getPixel(50, 50), 4, "to right mid")
        requireChannelNear(0xFF0000FF.toInt(), bmpRight.getPixel(99, 50), 4, "to right right")

        val bmpDiag = renderBox(scene, 3)
        requireChannelNear(0xFF000000.toInt(), bmpDiag.getPixel(0, 0), 4, "135deg top-left")
        requireChannelNear(0xFF808080.toInt(), bmpDiag.getPixel(50, 50), 4, "135deg center")
        requireChannelNear(0xFF808080.toInt(), bmpDiag.getPixel(99, 0), 4, "135deg top-right perpendicular")
        requireChannelNear(0xFFFFFFFF.toInt(), bmpDiag.getPixel(99, 99), 4, "135deg bottom-right")
    }

    private fun testTranslucentCompositeAndOcclusion() {
        val scene = SceneState()
        // Scrim `to top, rgba(0,0,0,0.8) 0%, transparent 50%` over solid white `background-color`
        val tail = encodeExgrTail(
            whole = true,
            upserts = listOf(
                TestGradientRow(
                    2,
                    0.5f,
                    1f,
                    0.5f,
                    0f,
                    listOf(0f to 0xCC000000.toInt(), 0.5f to 0x00000000, 1f to 0x00000000),
                ),
                TestGradientRow(
                    3,
                    0.5f,
                    0f,
                    0.5f,
                    1f,
                    listOf(0f to 0xFF112233.toInt(), 1f to 0xFF445566.toInt()),
                ),
            ),
        )
        scene.applyDelta(
            buildDeltaFrame(
                revision = 1L,
                whole = true,
                roots = intArrayOf(1, 2, 3),
                boxes = listOf(
                    TestBoxSpec(1, 100f, 100f, bgColor = 0),
                    TestBoxSpec(2, 100f, 100f, bgColor = 0xFFFFFFFF.toInt()),
                    TestBoxSpec(3, 100f, 100f, bgColor = 0),
                ),
                tail = tail,
            ),
        )
        requireTrue(!scene.gradients.isOpaque(2)) { "translucent scrim gradient must report isOpaque=false" }
        requireTrue(scene.gradients.isOpaque(3)) { "all-opaque gradient must report isOpaque=true" }

        val bmp = renderBox(scene, 2)
        // Bottom pixel: 0xCC (204/255 = 0.8) black over white -> 0x33 gray.
        requireChannelNear(0xFF333333.toInt(), bmp.getPixel(50, 99), 4, "scrim bottom over white")
        // Top pixel: 0x00 transparent over white -> pure white.
        requireChannelNear(0xFFFFFFFF.toInt(), bmp.getPixel(50, 0), 2, "scrim top over white")

        // Only the gradient on 3 covers the button. Remove the white base used for the pixel check.
        scene.nodes[2]!!.bgColor = 0
        scene.nodes[1]!!.flags = FLAG_PRESSABLE
        fun checkHit(expected: Int) {
            for (native in listOf(false, true)) {
                val hit = CanvasAccessibility.hitVirtualAt(scene, 20f, 20f, 100f, 100f, nativeViewsEnabled = native)
                requireEquals(expected, hit, "exploring the button with native views enabled=$native")
            }
        }
        requireTrue(scene.coveredByLaterSibling(1, 0f, 0f, 100f, 100f)) {
            "opaque linear gradient sibling must occlude earlier sibling"
        }
        requireTrue(scene.coveredByLaterSibling(1, 0f, 0f, 100f, 100f, cache = OcclusionSyncCache())) {
            "the native occlusion index includes opaque gradients"
        }
        val parent = SceneNode(4).apply {
            width = 100f
            height = 100f
            children = intArrayOf(3)
        }
        fun skipsParentFill() = isNodeOccludedByOpaqueChild(scene, parent, false, 0, false) { null }
        requireTrue(skipsParentFill()) { "an opaque child gradient covers the parent fill" }
        checkHit(-1)
        scene.trackNativeViews = true
        val before = scene.nativeViewLayoutSeq
        val clear = encodeExgrTail(whole = false, removals = intArrayOf(3))
        scene.applyDelta(buildDeltaFrame(2L, false, scene.roots, emptyList(), tail = clear))
        requireTrue(!skipsParentFill()) { "removing the gradient reveals the parent fill" }
        requireTrue(scene.nativeViewLayoutSeq != before) { "removing only the gradient invalidates native occlusion" }
        requireTrue(!scene.coveredByLaterSibling(1, 0f, 0f, 100f, 100f)) {
            "translucent scrim gradient must not occlude earlier sibling"
        }
        checkHit(1)

        // A painted overlay blocks a native surface even when the canvas button remains reachable.
        scene.nodes[1]!!.apply {
            kind = KIND_NATIVE_VIEW
            flags = 0
        }
        fun nativeHit() = CanvasAccessibility.hitVirtualAt(
            scene, 20f, 20f, 100f, 100f, nativeViewsEnabled = true, includeSentinels = true,
        )
        requireEquals(CanvasAccessibility.OPAQUE_BARRIER_SENTINEL, nativeHit(), "painted gradient over native view")
        fun tappedView() = hitTestScene(scene, 0, { null }, 20f, 20f, nativeViewsEnabled = true).nativeViewId
        requireEquals(0, tappedView(), "painted scrim intercepts taps")
        val transparent = TestGradientRow(2, 0f, 0f, 0f, 1f, listOf(0f to 0, 1f to 0))
        val invisible = encodeExgrTail(whole = false, upserts = listOf(transparent))
        scene.applyDelta(buildDeltaFrame(3L, false, scene.roots, emptyList(), tail = invisible))
        requireEquals(CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL, nativeHit(), "transparent gradient")
        requireEquals(1, tappedView(), "transparent gradient passes taps through")
        checkGradientCutout()
    }

    private fun checkGradientCutout() {
        // Only the left half of the native view is covered inside the fading group.
        val scene = SceneState().apply { trackNativeViews = true }
        val cover = TestGradientRow(3, 0f, 0f, 1f, 0f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt()))
        val boxes = listOf(
            TestBoxSpec(1, 100f, 100f),
            TestBoxSpec(2, 100f, 100f, bgColor = 0xFF0000FF.toInt()),
            TestBoxSpec(3, 50f, 100f),
        )
        val tail = encodeExgrTail(whole = true, upserts = listOf(cover))
        scene.applyDelta(buildDeltaFrame(1L, true, intArrayOf(1), boxes, tail = tail))
        scene.nodes[1]!!.apply {
            opacity = 0.5f
            children = intArrayOf(2, 3)
        }
        scene.nodes[2]!!.apply {
            kind = KIND_NATIVE_VIEW
            parentId = 1
        }
        scene.nodes[3]!!.parentId = 1
        fun checkCutouts(expected: Int) {
            for (cache in listOf(null, OcclusionSyncCache())) {
                val plan = resolveNativeBackdropPlan(scene, 2, cache = cache)
                requireEquals(expected, plan.finalCutouts.size, "gradient cutout with cache=${cache != null}")
                if (expected == 1) {
                    val cut = plan.finalCutouts.single()
                    requireTrue(cut.leftDp == 0f && cut.rightDp == 50f && cut.bottomDp == 100f) {
                        "only the covered half is cut out"
                    }
                }
            }
        }
        checkCutouts(1)
        val clear = encodeExgrTail(whole = false, removals = intArrayOf(3))
        scene.applyDelta(buildDeltaFrame(2L, false, scene.roots, emptyList(), tail = clear))
        checkCutouts(0)
    }

    private fun testLightDarkThemeUpdate() {
        val scene = SceneState()
        val lightTail = encodeExgrTail(
            whole = true,
            upserts = listOf(
                TestGradientRow(1, 0.5f, 0f, 0.5f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt())),
            ),
        )
        scene.applyDelta(
            buildDeltaFrame(
                revision = 1L,
                whole = true,
                roots = intArrayOf(1),
                boxes = listOf(TestBoxSpec(1, 80f, 80f)),
                tail = lightTail,
            ),
        )
        val bmpLight = renderBox(scene, 1)
        requireChannelNear(0xFFFF0000.toInt(), bmpLight.getPixel(40, 0), 4, "light theme top")

        scene.nodes[1]!!.renderDirty = false
        val darkTail = encodeExgrTail(
            whole = false,
            upserts = listOf(
                TestGradientRow(1, 0.5f, 0f, 0.5f, 1f, listOf(0f to 0xFF00FF00.toInt(), 1f to 0xFFFFFFFF.toInt())),
            ),
        )
        scene.applyDelta(
            buildDeltaFrame(
                revision = 2L,
                whole = false,
                roots = intArrayOf(1),
                boxes = emptyList(),
                tail = darkTail,
            ),
        )
        requireTrue(scene.nodes[1]!!.renderDirty) { "gradient theme update must dirty node RenderNode" }
        val bmpDark = renderBox(scene, 1)
        requireChannelNear(0xFF00FF00.toInt(), bmpDark.getPixel(40, 0), 4, "dark theme top")
        requireChannelNear(0xFFFFFFFF.toInt(), bmpDark.getPixel(40, 79), 4, "dark theme bottom")
    }

    private fun testBorderRadiusClipping() {
        val scene = SceneState()
        val tail = encodeExgrTail(
            whole = true,
            upserts = listOf(
                TestGradientRow(1, 0.5f, 0f, 0.5f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt())),
                TestGradientRow(2, 0.5f, 0f, 0.5f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt())),
            ),
        )
        scene.applyDelta(
            buildDeltaFrame(
                revision = 1L,
                whole = true,
                roots = intArrayOf(1, 2),
                boxes = listOf(
                    TestBoxSpec(1, 100f, 100f, rTL = 24f, rTR = 24f, rBR = 24f, rBL = 24f),
                    TestBoxSpec(2, 100f, 100f, rTL = 30f, rTR = 0f, rBR = 0f, rBL = 0f),
                ),
                tail = tail,
            ),
        )
        val uniform = renderBox(scene, 1)
        requireEquals(0, uniform.getPixel(1, 1), "uniform rounded top-left corner clipped")
        requireEquals(0, uniform.getPixel(98, 98), "uniform rounded bottom-right corner clipped")
        requireChannelNear(0xFF800080.toInt(), uniform.getPixel(50, 50), 4, "uniform rounded center painted")

        val nonUniform = renderBox(scene, 2)
        requireEquals(0, nonUniform.getPixel(1, 1), "non-uniform rounded top-left corner clipped")
        requireChannelNear(0xFFFF0000.toInt(), nonUniform.getPixel(98, 1), 4, "non-uniform sharp top-right painted")
        requireChannelNear(0xFF0000FF.toInt(), nonUniform.getPixel(98, 98), 4, "non-uniform sharp bottom-right painted")
    }

    private fun testZeroPerFrameShaderAllocation() {
        val scene = SceneState()
        val row = TestGradientRow(1, 0f, 0f, 1f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt()))
        scene.applyDelta(
            buildDeltaFrame(
                revision = 1L,
                whole = true,
                roots = intArrayOf(1),
                boxes = listOf(TestBoxSpec(1, 100f, 80f)),
                tail = encodeExgrTail(whole = true, upserts = listOf(row)),
            ),
        )
        val s1 = scene.gradients.paintFor(1, 100f, 80f)!!.shader
        val s2 = scene.gradients.paintFor(1, 100f, 80f)!!.shader
        requireTrue(s1 != null && s1 === s2) { "unchanged box size/spec must reuse exact LinearGradient Shader" }

        // Identical incremental upsert preserves cached shader and avoids dirtying.
        scene.nodes[1]!!.renderDirty = false
        scene.applyDelta(
            buildDeltaFrame(
                revision = 2L,
                whole = false,
                roots = intArrayOf(1),
                boxes = emptyList(),
                tail = encodeExgrTail(whole = false, upserts = listOf(row)),
            ),
        )
        val s3 = scene.gradients.paintFor(1, 100f, 80f)!!.shader
        requireTrue(s3 === s1) { "identical EXGR upsert must retain cached Shader" }
        requireTrue(!scene.nodes[1]!!.renderDirty) { "identical EXGR upsert must not dirty RenderNode" }

        val boxes = listOf(TestBoxSpec(1, 100f, 80f))
        val same = encodeExgrTail(whole = true, upserts = listOf(row))
        scene.applyDelta(buildDeltaFrame(3L, true, intArrayOf(1), boxes, tail = same))
        requireTrue(scene.gradients.paintFor(1, 100f, 80f)!!.shader === s1) {
            "whole EXGR tail with identical spec must retain cached Shader"
        }

        // Box resize allocates once for new size and caches that instance.
        val sResized = scene.gradients.paintFor(1, 200f, 80f)!!.shader
        requireTrue(sResized != null && sResized !== s1) { "box resize must rebuild LinearGradient Shader" }
        requireTrue(scene.gradients.paintFor(1, 200f, 80f)!!.shader === sResized) {
            "repeated draw at resized bounds must reuse rebuilt Shader"
        }

        // Changed stop colors rebuild Shader.
        val changed = TestGradientRow(1, 0f, 0f, 1f, 1f, listOf(0f to 0xFF00FF00.toInt(), 1f to 0xFF0000FF.toInt()))
        scene.applyDelta(
            buildDeltaFrame(
                revision = 4L,
                whole = false,
                roots = intArrayOf(1),
                boxes = emptyList(),
                tail = encodeExgrTail(whole = false, upserts = listOf(changed)),
            ),
        )
        val sChanged = scene.gradients.paintFor(1, 200f, 80f)!!.shader
        requireTrue(sChanged != null && sChanged !== sResized) { "changed colors must rebuild LinearGradient Shader" }
        scene.applyDelta(buildDeltaFrame(5L, true, intArrayOf(1), boxes))
        requireTrue(!scene.gradients.hasGradient(1)) { "whole scene without a gradient must evict the old shader" }
    }

    private fun testRemovalsAndMalformedExgrFailClosed() {
        val scene = SceneState()
        val solid = 0xFF00FF00.toInt()
        val row = TestGradientRow(1, 0f, 0f, 1f, 1f, listOf(0f to 0xFFFF0000.toInt(), 1f to 0xFF0000FF.toInt()))
        scene.applyDelta(
            buildDeltaFrame(
                revision = 1L,
                whole = true,
                roots = intArrayOf(1),
                boxes = listOf(TestBoxSpec(1, 100f, 80f, bgColor = solid)),
                tail = encodeExgrTail(whole = true, upserts = listOf(row)),
            ),
        )
        requireChannelNear(0xFF800080.toInt(), renderBox(scene, 1).getPixel(50, 40), 4, "gradient over solid")
        scene.nodes[1]!!.renderDirty = false
        scene.applyDelta(
            buildDeltaFrame(
                revision = 2L,
                whole = false,
                roots = intArrayOf(1),
                boxes = emptyList(),
                tail = encodeExgrTail(whole = false, removals = intArrayOf(1)),
            ),
        )
        requireTrue(!scene.gradients.hasGradient(1)) { "EXGR removal must clear gradient entry" }
        requireTrue(scene.nodes[1]!!.renderDirty) { "EXGR removal must dirty RenderNode" }
        requireEquals(null, scene.gradients.paintFor(1, 100f, 80f), "removed gradient returns null paint")
        requireEquals(solid, renderBox(scene, 1).getPixel(50, 40), "solid background after EXGR removal")

        // Re-add then remove node via Scene removedIds.
        scene.applyDelta(
            buildDeltaFrame(
                revision = 3L,
                whole = false,
                roots = intArrayOf(1),
                boxes = emptyList(),
                tail = encodeExgrTail(whole = false, upserts = listOf(row)),
            ),
        )
        requireTrue(scene.gradients.hasGradient(1)) { "gradient re-added" }
        scene.applyDelta(
            buildDeltaFrame(
                revision = 4L,
                whole = false,
                roots = IntArray(0),
                boxes = emptyList(),
                removed = intArrayOf(1),
            ),
        )
        requireTrue(!scene.gradients.hasGradient(1)) { "node removal must evict gradient entry" }

        // Fail-closed malformed EXGR checks.
        val valid = encodeExgrTail(whole = true, upserts = listOf(row))
        fun expectFail(label: String, bytes: ByteArray) {
            var threw = false
            try {
                scene.gradients.applyTail(ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN), scene, whole = true)
            } catch (_: IllegalStateException) {
                threw = true
            }
            requireTrue(threw) { "malformed EXGR ($label) must throw IllegalStateException" }
        }
        expectFail("truncated", valid.copyOf(valid.size - 1))
        expectFail("bad flags", valid.clone().also { it[4] = 2 })
        expectFail("incremental table in a whole scene", valid.clone().also { it[4] = 0 })
        expectFail("stop count 1", valid.clone().also { it[33] = 1 })
        expectFail("stop count 17", valid.clone().also { it[33] = 17 })
        val nanBytes = valid.clone()
        val nanBits = java.lang.Float.floatToRawIntBits(Float.NaN)
        nanBytes[17] = (nanBits and 0xFF).toByte()
        nanBytes[18] = ((nanBits ushr 8) and 0xFF).toByte()
        nanBytes[19] = ((nanBits ushr 16) and 0xFF).toByte()
        nanBytes[20] = ((nanBits ushr 24) and 0xFF).toByte()
        expectFail("NaN coord", nanBytes)
        val reversed = encodeExgrTail(
            whole = true,
            upserts = listOf(TestGradientRow(1, 0f, 0f, 1f, 1f, listOf(0.8f to 0xFFFF0000.toInt(), 0.2f to 0xFF0000FF.toInt()))),
        )
        expectFail("decreasing stops", reversed)
    }
}
