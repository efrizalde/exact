package exact.android

import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.roundToInt

internal class VectorIconCache<T : Any> {
    private data class Key<T>(
        val record: T,
        val width: Float,
        val height: Float,
        val dark: Boolean,
        val ink: Int,
        val part: Int,
    )

    // At most 864 KiB of ARGB pixels. Display lists may still reference an evicted bitmap.
    private val pixels = object : LinkedHashMap<Key<T>, Bitmap>(32, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Key<T>, Bitmap>) = size > 24
    }

    fun clear() = pixels.clear()

    fun raster(
        record: T,
        width: Float,
        height: Float,
        dark: Boolean,
        ink: Int,
        part: Int,
        draw: (Canvas) -> Unit,
    ): Bitmap? {
        if (width !in 1f..96f || height !in 1f..96f) return null
        return pixels.getOrPut(Key(record, width, height, dark, ink, part)) {
            val bitmap = Bitmap.createBitmap(ceil(width).toInt(), ceil(height).toInt(), Bitmap.Config.ARGB_8888)
            draw(Canvas(bitmap))
            bitmap
        }
    }
}

/**
 * Session-scoped HWUI inline-`<svg>` renderer decoding baked `assets/vectors.bin`
 * (`vector/src/record.rs`) and applying live `EXVC` `Table::VectorPaint` overrides (`P12`).
 */
class ExactVectorRenderer(private val assets: AssetManager) {
    private class PaintSpec(
        val kind: Int, // 0=none, 1=current, 2=color, 3=row
        val lightRgba: Int = 0,
        val darkRgba: Int = 0,
        val rowIndex: Int = -1,
    )

    private class ShapeSpec(
        val path: Path,
        val fill: PaintSpec,
        val fillOpacity: Float,
        val stroke: PaintSpec,
        val strokeOpacity: Float,
        val width: Float,
        val cap: Paint.Cap,
        val join: Paint.Join,
        val miter: Float,
        val dashEffect: DashPathEffect?,
    )

    private class RecNode(
        val parent: Int,
        val transform: Matrix?,
        val opacity: Float,
        val shape: ShapeSpec?,
        var children: IntArray = EMPTY_INTS,
    )

    private class DynamicRow(val site: Int, val what: Int)

    private class VectorRecord(
        val hasViewBox: Boolean,
        val vbX: Float,
        val vbY: Float,
        val vbW: Float,
        val vbH: Float,
        val align: Int,
        val slice: Boolean,
        val nodes: Array<RecNode>,
        val roots: IntArray,
        val rows: Array<DynamicRow>,
    )

    private class PartOverride(
        val flags: Int, // bit 0=fill, bit 1=stroke, bit 2=current
        val fillArgb: Int,
        val strokeArgb: Int,
        val currentArgb: Int,
    )

    private class NodeVectorState(
        val site: Int,
        val effectiveDark: Boolean,
        val hasCurrent: Boolean,
        val currentArgb: Int,
        val overrides: HashMap<Int, PartOverride>,
    )

    private var catalogueLoaded = false
    private val records = HashMap<Int, VectorRecord>(64)
    private val nodeStates = HashMap<Int, NodeVectorState>(64)
    private val icons = VectorIconCache<VectorRecord>()
    private val iconBounds = Rect()
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private var rowColorsScratch = IntArray(8)
    private var drawStack = IntArray(32)

    fun attach(scene: SceneState) {
        scene.vectorTailHook = { buf, markDirty -> applyTail(buf, markDirty) }
        scene.vectorClearHook = { clear() }
        scene.vectorRemoveHook = { id -> removeNode(id) }
    }

    fun clear() {
        nodeStates.clear()
        icons.clear()
    }

    fun removeNode(nodeId: Int) {
        nodeStates.remove(nodeId)
    }

    fun applyTail(buf: ByteBuffer, markDirty: (Int) -> Unit) {
        if (buf.remaining() < 4) return
        val startPos = buf.position()
        val magic = buf.int
        if (magic != VECTOR_TAIL_MAGIC) {
            buf.position(startPos)
            return
        }
        check(buf.remaining() >= 9) { "truncated EXVC vector tail header" }
        val whole = buf.get().toInt() != 0
        val remCount = buf.int
        check(remCount >= 0 && remCount <= buf.remaining() / 4) {
            "truncated EXVC removal list: count=$remCount remaining=${buf.remaining()}"
        }
        val removed = IntArray(remCount) { buf.int }
        check(buf.remaining() >= 4) { "truncated EXVC upsert count" }
        val upsertCount = buf.int
        check(upsertCount >= 0 && upsertCount <= buf.remaining() / 17) {
            "truncated EXVC upserts: count=$upsertCount remaining=${buf.remaining()}"
        }

        val parsed = ArrayList<Pair<Int, NodeVectorState>>(upsertCount)
        for (i in 0 until upsertCount) {
            check(buf.remaining() >= 17) { "truncated EXVC row header" }
            val nodeId = buf.int
            val site = buf.int
            val flags = buf.get().toInt() and 0xFF
            val currentArgb = buf.int
            val ovCount = buf.int
            check(ovCount >= 0 && ovCount <= buf.remaining() / 17) {
                "truncated EXVC overrides: count=$ovCount remaining=${buf.remaining()}"
            }
            val overrides = HashMap<Int, PartOverride>(ovCount)
            for (j in 0 until ovCount) {
                val relSite = buf.int
                val pflags = buf.get().toInt() and 0xFF
                val fillArgb = buf.int
                val strokeArgb = buf.int
                val curArgb = buf.int
                overrides[relSite] = PartOverride(pflags, fillArgb, strokeArgb, curArgb)
            }
            parsed.add(
                nodeId to NodeVectorState(
                    site = site,
                    effectiveDark = (flags and 1) != 0,
                    hasCurrent = (flags and 2) != 0,
                    currentArgb = currentArgb,
                    overrides = overrides,
                ),
            )
        }

        if (whole) nodeStates.clear()
        for (id in removed) {
            if (nodeStates.remove(id) != null) markDirty(id)
        }
        for ((id, state) in parsed) {
            nodeStates[id] = state
            markDirty(id)
        }
    }

    fun currentColorOf(nodeId: Int, fallbackInk: Int, lightInk: Int, darkInk: Int): Int {
        val st = nodeStates[nodeId] ?: return fallbackInk
        return if (st.hasCurrent && (st.currentArgb ushr 24) != 0) {
            st.currentArgb
        } else if (st.effectiveDark) {
            darkInk
        } else {
            lightInk
        }
    }

    fun draw(
        canvas: Canvas,
        nodeId: Int,
        wPx: Float,
        hPx: Float,
        density: Float,
        lightInk: Int,
        darkInk: Int,
    ) {
        if (wPx <= 0f || hPx <= 0f) return
        val state = nodeStates[nodeId] ?: return
        ensureCatalogue()
        val record = checkNotNull(records[state.site]) {
            "missing assets/vectors.bin record for site ${state.site}"
        }
        if (record.roots.isEmpty()) return

        val dark = state.effectiveDark
        val schemeInk = if (dark) darkInk else lightInk
        val rootCurrent = if (state.hasCurrent) state.currentArgb else schemeInk
        val rowCount = record.rows.size
        val rowColors = if (rowCount == 0) {
            EMPTY_INTS
        } else {
            if (rowColorsScratch.size < rowCount) rowColorsScratch = IntArray(rowCount)
            for (idx in 0 until rowCount) {
                val row = record.rows[idx]
                val ov = state.overrides[row.site]
                rowColorsScratch[idx] = when (row.what) {
                    0 -> if (ov != null && (ov.flags and 1) != 0) ov.fillArgb else schemeInk
                    1 -> if (ov != null && (ov.flags and 2) != 0) ov.strokeArgb else schemeInk
                    else -> if (ov != null && (ov.flags and 4) != 0) ov.currentArgb else schemeInk
                }
            }
            rowColorsScratch
        }

        // A viewBox fixes scale independently of density. A single live paint fits in the key
        // without retaining or copying the scratch array.
        if (canvas.isHardwareAccelerated && record.hasViewBox && rowCount <= 1) {
            val part = if (rowCount == 0) 0 else rowColors[0]
            val icon = icons.raster(record, wPx, hPx, dark, rootCurrent, part) {
                paintRecord(it, record, wPx, hPx, density, dark, rootCurrent, rowColors)
            }
            if (icon != null) {
                iconBounds.set(0, 0, icon.width, icon.height)
                canvas.drawBitmap(icon, null, iconBounds, null)
                return
            }
        }
        paintRecord(canvas, record, wPx, hPx, density, dark, rootCurrent, rowColors)
    }

    private fun paintRecord(
        canvas: Canvas,
        record: VectorRecord,
        wPx: Float,
        hPx: Float,
        density: Float,
        dark: Boolean,
        rootCurrent: Int,
        rowColors: IntArray,
    ) {
        val save = canvas.save()
        canvas.clipRect(0f, 0f, wPx, hPx)
        if (record.hasViewBox) {
            if (!record.vbW.isFinite() || !record.vbH.isFinite() || record.vbW <= 0f || record.vbH <= 0f) {
                canvas.restoreToCount(save)
                return
            }
            var sx = wPx / record.vbW
            var sy = hPx / record.vbH
            var ax = 0f
            var ay = 0f
            if (record.align != 0) {
                val s = if (record.slice) maxOf(sx, sy) else minOf(sx, sy)
                sx = s
                sy = s
                ax = ((record.align - 1) % 3) * 0.5f
                ay = ((record.align - 1) / 3) * 0.5f
            }
            val tx = -record.vbX * sx + (wPx - record.vbW * sx) * ax
            val ty = -record.vbY * sy + (hPx - record.vbH * sy) * ay
            if (!sx.isFinite() || !sy.isFinite() || !tx.isFinite() || !ty.isFinite()) {
                canvas.restoreToCount(save)
                return
            }
            canvas.translate(tx, ty)
            canvas.scale(sx, sy)
        } else {
            canvas.scale(density, density)
        }
        drawRecordNodes(canvas, record, dark, rootCurrent, rowColors)
        canvas.restoreToCount(save)
    }

    private fun pushDraw(sp: Int, value: Int): Int {
        if (sp >= drawStack.size) {
            drawStack = drawStack.copyOf(drawStack.size * 2)
        }
        drawStack[sp] = value
        return sp + 1
    }

    private fun drawRecordNodes(
        canvas: Canvas,
        record: VectorRecord,
        dark: Boolean,
        rootCurrent: Int,
        rowColors: IntArray,
    ) {
        var sp = 0
        for (i in record.roots.size - 1 downTo 0) {
            sp = pushDraw(sp, record.roots[i])
        }
        while (sp > 0) {
            val entry = drawStack[--sp]
            if (entry < 0) {
                canvas.restoreToCount(-(entry + 1))
                continue
            }
            val node = record.nodes[entry]
            if (!node.opacity.isFinite() || node.opacity <= 0f) continue
            val shape = node.shape
            val needSave = node.transform != null || node.opacity < 0.999f
            val saved = if (needSave) canvas.save() else -1
            val useLayerAlpha = node.opacity < 0.999f &&
                (shape == null || (shape.fill.kind != PAINT_NONE && shape.stroke.kind != PAINT_NONE))
            val mulOpacity = if (node.opacity < 0.999f && !useLayerAlpha) node.opacity else 1f
            if (useLayerAlpha) {
                canvas.saveLayerAlpha(null, (node.opacity * 255f).roundToInt().coerceIn(0, 255))
            }
            if (node.transform != null) {
                canvas.concat(node.transform)
            }
            if (shape != null) {
                if (shape.fill.kind != PAINT_NONE) {
                    val argb = resolvePaint(shape.fill, shape.fillOpacity * mulOpacity, dark, rootCurrent, rowColors)
                    if ((argb ushr 24) != 0) {
                        fillPaint.color = argb
                        canvas.drawPath(shape.path, fillPaint)
                    }
                }
                if (shape.stroke.kind != PAINT_NONE && shape.width.isFinite() && shape.width > 0f) {
                    val argb = resolvePaint(shape.stroke, shape.strokeOpacity * mulOpacity, dark, rootCurrent, rowColors)
                    if ((argb ushr 24) != 0) {
                        strokePaint.color = argb
                        strokePaint.strokeWidth = shape.width
                        strokePaint.strokeCap = shape.cap
                        strokePaint.strokeJoin = shape.join
                        strokePaint.strokeMiter = shape.miter
                        strokePaint.pathEffect = shape.dashEffect
                        canvas.drawPath(shape.path, strokePaint)
                    }
                }
                if (saved >= 0) canvas.restoreToCount(saved)
            } else {
                if (saved >= 0) sp = pushDraw(sp, -(saved + 1))
                val children = node.children
                for (i in children.size - 1 downTo 0) {
                    sp = pushDraw(sp, children[i])
                }
            }
        }
    }

    private fun resolvePaint(
        paint: PaintSpec,
        opacity: Float,
        dark: Boolean,
        rootCurrent: Int,
        rowColors: IntArray,
    ): Int = when (paint.kind) {
        PAINT_CURRENT -> applyOpacityArgb(rootCurrent, opacity)
        PAINT_COLOR -> rgbaToArgbWithOpacity(if (dark) paint.darkRgba else paint.lightRgba, opacity)
        PAINT_ROW -> {
            val idx = paint.rowIndex
            if (idx in rowColors.indices) applyOpacityArgb(rowColors[idx], opacity) else 0
        }
        else -> 0
    }

    private fun ensureCatalogue() {
        if (catalogueLoaded) return
        val bytes = try {
            assets.open("vectors.bin").use { it.readBytes() }
        } catch (e: Throwable) {
            throw IllegalStateException("failed to open assets/vectors.bin", e)
        }
        val decoded = decodeCatalogue(bytes)
        records.clear()
        records.putAll(decoded)
        catalogueLoaded = true
    }

    private fun decodeCatalogue(bytes: ByteArray): HashMap<Int, VectorRecord> {
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        check(buf.remaining() >= 4) { "truncated assets/vectors.bin header" }
        val count = buf.int
        check(count >= 0 && count <= buf.remaining() / 12) {
            "invalid assets/vectors.bin entry count: $count remaining=${buf.remaining()}"
        }
        val decoded = HashMap<Int, VectorRecord>(count)
        for (i in 0 until count) {
            check(buf.remaining() >= 8) { "truncated assets/vectors.bin entry header at $i" }
            val site = buf.int
            val length = buf.int
            check(!decoded.containsKey(site)) { "duplicate assets/vectors.bin site: $site" }
            if (length == 0) {
                check(buf.remaining() >= 4) { "truncated assets/vectors.bin alias at $i" }
                val alias = buf.int
                val target = checkNotNull(decoded[alias]) {
                    "unresolved assets/vectors.bin alias $site -> $alias"
                }
                decoded[site] = target
            } else {
                check(length > 0 && length <= buf.remaining()) {
                    "truncated assets/vectors.bin record: len=$length remaining=${buf.remaining()}"
                }
                val start = buf.position()
                val slice = ByteBuffer.wrap(bytes, start, length).order(ByteOrder.LITTLE_ENDIAN)
                decoded[site] = decodeRecord(slice)
                check(!slice.hasRemaining()) {
                    "trailing bytes in assets/vectors.bin record for site $site: ${slice.remaining()}"
                }
                buf.position(start + length)
            }
        }
        check(!buf.hasRemaining()) { "trailing bytes in assets/vectors.bin: ${buf.remaining()}" }
        return decoded
    }

    private fun decodeRecord(r: ByteBuffer): VectorRecord {
        check(r.remaining() >= 6) { "truncated vectors.bin record header" }
        val flags = r.get().toInt() and 0xFF
        val align = r.get().toInt() and 0xFF
        check(align <= 9) { "invalid vectors.bin align: $align" }
        val nodeCount = r.short.toInt() and 0xFFFF
        val rowCount = r.short.toInt() and 0xFFFF
        val hasViewBox = (flags and 1) != 0
        val slice = (flags and 2) != 0
        val vbX: Float
        val vbY: Float
        val vbW: Float
        val vbH: Float
        if (hasViewBox) {
            check(r.remaining() >= 16) { "truncated vectors.bin viewBox" }
            vbX = readFiniteFloat(r, "viewBox x")
            vbY = readFiniteFloat(r, "viewBox y")
            vbW = readFiniteFloat(r, "viewBox width")
            vbH = readFiniteFloat(r, "viewBox height")
        } else {
            vbX = 0f; vbY = 0f; vbW = 0f; vbH = 0f
        }
        if ((flags and 4) != 0) {
            check(r.remaining() >= 2) { "truncated vectors.bin label length" }
            val labelLen = r.short.toInt() and 0xFFFF
            check(labelLen <= r.remaining()) { "truncated vectors.bin label" }
            r.position(r.position() + labelLen)
        }
        check(nodeCount <= r.remaining() / 4) {
            "truncated vectors.bin nodes: count=$nodeCount remaining=${r.remaining()}"
        }

        val childLists = Array(nodeCount) { ArrayList<Int>(4) }
        val rootList = ArrayList<Int>(4)
        val isShape = BooleanArray(nodeCount)
        val nodes = Array(nodeCount) { idx ->
            check(r.remaining() >= 4) { "truncated vectors.bin node header at $idx" }
            val parentRaw = r.short.toInt() and 0xFFFF
            val parent = if (parentRaw == 0xFFFF) -1 else parentRaw
            if (parent < 0) {
                rootList.add(idx)
            } else {
                check(parent < idx) { "invalid vectors.bin parent $parent for node $idx" }
                check(!isShape[parent]) { "invalid vectors.bin shape parent $parent for node $idx" }
                childLists[parent].add(idx)
            }
            val kind = r.get().toInt() and 0xFF
            isShape[idx] = kind != 0
            val bits = r.get().toInt() and 0xFF
            val transform = if ((bits and 1) != 0) {
                check(r.remaining() >= 24) { "truncated vectors.bin transform" }
                val a = readFiniteFloat(r, "transform a")
                val b = readFiniteFloat(r, "transform b")
                val c = readFiniteFloat(r, "transform c")
                val d = readFiniteFloat(r, "transform d")
                val e = readFiniteFloat(r, "transform e")
                val f = readFiniteFloat(r, "transform f")
                Matrix().apply {
                    setValues(floatArrayOf(a, c, e, b, d, f, 0f, 0f, 1f))
                }
            } else {
                null
            }
            val opacity = if ((bits and 2) != 0) {
                check(r.remaining() >= 4) { "truncated vectors.bin opacity" }
                readFiniteFloat(r, "opacity")
            } else {
                1f
            }
            val shape = if (kind != 0) {
                val fill = readPaint(r, rowCount)
                val fillOpacity = if ((bits and 32) != 0) {
                    check(r.remaining() >= 4) { "truncated vectors.bin fillOpacity" }
                    readFiniteFloat(r, "fillOpacity")
                } else {
                    1f
                }
                val evenOdd = (bits and 4) != 0
                var stroke = PAINT_SPEC_NONE
                var strokeOpacity = 1f
                var width = 1f
                var cap = Paint.Cap.BUTT
                var join = Paint.Join.MITER
                var miter = 4f
                var dashEffect: DashPathEffect? = null
                if ((bits and 8) != 0) {
                    stroke = readPaint(r, rowCount)
                    check(r.remaining() >= 10) { "truncated vectors.bin stroke" }
                    width = readFiniteFloat(r, "stroke width")
                    check(width >= 0f) { "negative vectors.bin stroke width: $width" }
                    cap = when (r.get().toInt() and 0xFF) {
                        0 -> Paint.Cap.BUTT
                        1 -> Paint.Cap.ROUND
                        2 -> Paint.Cap.SQUARE
                        else -> throw IllegalStateException("unknown vectors.bin stroke cap")
                    }
                    join = when (r.get().toInt() and 0xFF) {
                        0 -> Paint.Join.MITER
                        1 -> Paint.Join.ROUND
                        2 -> Paint.Join.BEVEL
                        else -> throw IllegalStateException("unknown vectors.bin stroke join")
                    }
                    miter = readFiniteFloat(r, "stroke miter")
                    check(miter >= 1f) { "invalid vectors.bin stroke miter: $miter" }
                    if ((bits and 16) != 0) {
                        check(r.remaining() >= 1) { "truncated vectors.bin dashCount" }
                        val dashCount = r.get().toInt() and 0xFF
                        check(r.remaining() >= dashCount * 4 + 4) { "truncated vectors.bin dashes" }
                        val dashes = FloatArray(dashCount) { readFiniteFloat(r, "dash length") }
                        val dashOffset = readFiniteFloat(r, "dash offset")
                        var dashSum = 0.0
                        var dashesValid = dashes.size >= 2 && (dashes.size and 1) == 0
                        for (d in dashes) {
                            if (d < 0f) {
                                dashesValid = false
                                break
                            }
                            dashSum += d.toDouble()
                        }
                        if (dashesValid && dashSum.isFinite() && dashSum >= MIN_DASH_PERIOD && dashSum <= Float.MAX_VALUE.toDouble()) {
                            dashEffect = DashPathEffect(dashes, dashOffset)
                        }
                    }
                    if ((bits and 64) != 0) {
                        check(r.remaining() >= 4) { "truncated vectors.bin strokeOpacity" }
                        strokeOpacity = readFiniteFloat(r, "strokeOpacity")
                    }
                }
                val path = decodeGeometry(kind, r, evenOdd)
                ShapeSpec(
                    path = path,
                    fill = fill,
                    fillOpacity = fillOpacity,
                    stroke = stroke,
                    strokeOpacity = strokeOpacity,
                    width = width,
                    cap = cap,
                    join = join,
                    miter = miter,
                    dashEffect = dashEffect,
                )
            } else {
                null
            }
            RecNode(parent = parent, transform = transform, opacity = opacity, shape = shape)
        }
        for (i in 0 until nodeCount) {
            val list = childLists[i]
            if (list.isNotEmpty()) {
                nodes[i].children = IntArray(list.size) { list[it] }
            }
        }
        check(r.remaining() >= rowCount * 5) { "truncated vectors.bin dynamic rows" }
        val rows = Array(rowCount) {
            val site = r.int
            val what = r.get().toInt() and 0xFF
            check(what <= 2) { "unknown vectors.bin dynamic row kind: $what" }
            DynamicRow(site, what)
        }
        return VectorRecord(
            hasViewBox = hasViewBox,
            vbX = vbX,
            vbY = vbY,
            vbW = vbW,
            vbH = vbH,
            align = align,
            slice = slice,
            nodes = nodes,
            roots = IntArray(rootList.size) { rootList[it] },
            rows = rows,
        )
    }

    private fun readPaint(r: ByteBuffer, rowCount: Int): PaintSpec {
        check(r.remaining() >= 1) { "truncated vectors.bin paint tag" }
        return when (val tag = r.get().toInt() and 0xFF) {
            0 -> PAINT_SPEC_NONE
            1 -> PAINT_SPEC_CURRENT
            2 -> {
                check(r.remaining() >= 4) { "truncated vectors.bin solid paint" }
                val c = r.int
                PaintSpec(PAINT_COLOR, c, c)
            }
            3 -> {
                check(r.remaining() >= 8) { "truncated vectors.bin paired paint" }
                PaintSpec(PAINT_COLOR, r.int, r.int)
            }
            4 -> {
                check(r.remaining() >= 2) { "truncated vectors.bin row paint" }
                val rowIndex = r.short.toInt() and 0xFFFF
                check(rowIndex < rowCount) { "vectors.bin row paint index out of range: $rowIndex >= $rowCount" }
                PaintSpec(PAINT_ROW, rowIndex = rowIndex)
            }
            else -> throw IllegalStateException("unknown vectors.bin paint tag: $tag")
        }
    }

    private fun decodeGeometry(kind: Int, r: ByteBuffer, evenOdd: Boolean): Path {
        val p = Path()
        p.fillType = if (evenOdd) Path.FillType.EVEN_ODD else Path.FillType.WINDING
        when (kind) {
            1 -> {
                check(r.remaining() >= 2) { "truncated vectors.bin path verb count" }
                val n = r.short.toInt() and 0xFFFF
                check(r.remaining() >= n) { "truncated vectors.bin path verbs" }
                val verbs = ByteArray(n)
                r.get(verbs)
                for (i in 0 until n) {
                    when (val verb = verbs[i].toInt() and 0xFF) {
                        0 -> {
                            check(r.remaining() >= 8) { "truncated vectors.bin moveTo" }
                            p.moveTo(readFiniteFloat(r, "moveTo x"), readFiniteFloat(r, "moveTo y"))
                        }
                        1 -> {
                            check(r.remaining() >= 8) { "truncated vectors.bin lineTo" }
                            p.lineTo(readFiniteFloat(r, "lineTo x"), readFiniteFloat(r, "lineTo y"))
                        }
                        2 -> {
                            check(r.remaining() >= 24) { "truncated vectors.bin cubicTo" }
                            p.cubicTo(
                                readFiniteFloat(r, "cubicTo x1"),
                                readFiniteFloat(r, "cubicTo y1"),
                                readFiniteFloat(r, "cubicTo x2"),
                                readFiniteFloat(r, "cubicTo y2"),
                                readFiniteFloat(r, "cubicTo x3"),
                                readFiniteFloat(r, "cubicTo y3"),
                            )
                        }
                        3 -> p.close()
                        else -> throw IllegalStateException("unknown vectors.bin path verb: $verb")
                    }
                }
            }
            2 -> {
                check(r.remaining() >= 16) { "truncated vectors.bin ellipse" }
                val cx = readFiniteFloat(r, "ellipse cx")
                val cy = readFiniteFloat(r, "ellipse cy")
                val rx = readFiniteFloat(r, "ellipse rx")
                val ry = readFiniteFloat(r, "ellipse ry")
                val kx = rx * KAPPA
                val ky = ry * KAPPA
                p.moveTo(cx + rx, cy)
                p.cubicTo(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry)
                p.cubicTo(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy)
                p.cubicTo(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry)
                p.cubicTo(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy)
                p.close()
            }
            3 -> {
                check(r.remaining() >= 24) { "truncated vectors.bin rect" }
                val x = readFiniteFloat(r, "rect x")
                val y = readFiniteFloat(r, "rect y")
                val w = readFiniteFloat(r, "rect w")
                val h = readFiniteFloat(r, "rect h")
                val rx = readFiniteFloat(r, "rect rx")
                val ry = readFiniteFloat(r, "rect ry")
                if (rx <= 0f || ry <= 0f) {
                    p.moveTo(x, y)
                    p.lineTo(x + w, y)
                    p.lineTo(x + w, y + h)
                    p.lineTo(x, y + h)
                    p.close()
                } else {
                    val kx = rx * KAPPA
                    val ky = ry * KAPPA
                    val rr = x + w
                    val bb = y + h
                    p.moveTo(x + rx, y)
                    p.lineTo(rr - rx, y)
                    p.cubicTo(rr - rx + kx, y, rr, y + ry - ky, rr, y + ry)
                    p.lineTo(rr, bb - ry)
                    p.cubicTo(rr, bb - ry + ky, rr - rx + kx, bb, rr - rx, bb)
                    p.lineTo(x + rx, bb)
                    p.cubicTo(x + rx - kx, bb, x, bb - ry + ky, x, bb - ry)
                    p.lineTo(x, y + ry)
                    p.cubicTo(x, y + ry - ky, x + rx - kx, y, x + rx, y)
                    p.close()
                }
            }
            else -> throw IllegalStateException("unknown vectors.bin geometry kind: $kind")
        }
        return p
    }

    private companion object {
        const val KAPPA = 0.5522848f
        const val MIN_DASH_PERIOD = 1e-3
        const val PAINT_NONE = 0
        const val PAINT_CURRENT = 1
        const val PAINT_COLOR = 2
        const val PAINT_ROW = 3
        val PAINT_SPEC_NONE = PaintSpec(PAINT_NONE)
        val PAINT_SPEC_CURRENT = PaintSpec(PAINT_CURRENT)
        val EMPTY_INTS = IntArray(0)

        fun readFiniteFloat(r: ByteBuffer, label: String): Float {
            val v = r.float
            check(v.isFinite()) { "non-finite vectors.bin $label: $v" }
            return v
        }

        fun rgbaToArgbWithOpacity(rgba: Int, opacity: Float): Int {
            if (!opacity.isFinite() || opacity <= 0f) return 0
            val baseA = rgba and 0xFF
            val a = (baseA * opacity).roundToInt().coerceIn(0, 255)
            if (a == 0) return 0
            val r = (rgba ushr 24) and 0xFF
            val g = (rgba ushr 16) and 0xFF
            val b = (rgba ushr 8) and 0xFF
            return (a shl 24) or (r shl 16) or (g shl 8) or b
        }

        fun applyOpacityArgb(argb: Int, opacity: Float): Int {
            if (!opacity.isFinite() || opacity <= 0f) return 0
            val baseA = (argb ushr 24) and 0xFF
            val a = (baseA * opacity).roundToInt().coerceIn(0, 255)
            return if (a == 0) 0 else (a shl 24) or (argb and 0x00FFFFFF)
        }
    }
}
