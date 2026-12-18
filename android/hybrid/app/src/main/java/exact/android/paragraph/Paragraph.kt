package exact.android

import android.graphics.Canvas
import android.text.SpannableString
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.style.MetricAffectingSpan
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil

internal const val INLINE_PARAGRAPHS = true

internal class PlanTextMeasurer(density: Float, fonts: ExactFontRegistry?, shaper: Any?) :
    TextMeasurer(density, fonts, shaper) {
    fun measureRuns(
        text: String,
        fontSize: Float,
        fontWeight: Int,
        fontFamily: Int,
        italic: Boolean,
        lineHeight: Float,
        tabularNums: Boolean,
        maxWidth: Float,
        maxLines: Int,
        out: FloatArray,
        runs: ByteArray?,
    ) {
        if (runs == null || text.isEmpty()) {
            measure(text, fontSize, fontWeight, fontFamily, italic, lineHeight, tabularNums, maxWidth, maxLines, out)
            return
        }
        val paint = paintFor(fontSize, fontWeight, fontFamily, italic, tabularNums)
        val width = if (maxWidth.isFinite()) ceil(maxWidth * density).toInt() else Int.MAX_VALUE
        measureLines(styledText(text, runs), paint, width, lineHeight, maxLines, out)
    }

    private fun styledText(text: String, runs: ByteArray): SpannableString {
        val result = SpannableString(text)
        val buf = ByteBuffer.wrap(runs).order(ByteOrder.LITTLE_ENDIAN)
        var start = 0
        while (buf.hasRemaining()) {
            val end = buf.int
            val size = buf.float
            val weight = buf.short.toInt() and 0xFFFF
            val family = buf.short.toInt() and 0xFFFF
            val paint = paintFor(size, weight, family, buf.get().toInt() != 0, buf.get().toInt() != 0)
            if (end > start) result.setSpan(InlineStyle(paint), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            start = end
        }
        return result
    }
}

internal class InlineStyle(private val style: TextPaint, private val decoration: Int = 0) : MetricAffectingSpan() {
    override fun updateMeasureState(paint: TextPaint) {
        paint.textSize = style.textSize
        paint.typeface = style.typeface
        paint.fontFeatureSettings = style.fontFeatureSettings
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        paint.color = style.color
        paint.isUnderlineText = (decoration and 1) != 0
        paint.isStrikeThruText = (decoration and 2) != 0
    }
}

/** Inline leaves have no layout boxes. The paragraph owns both their paint and their spoken text. */
internal fun SceneState.textRuns(node: SceneNode, accessible: Boolean, visit: (SceneNode) -> Unit) {
    if (node.kind != KIND_TEXT || node.isCovered || (accessible && (node.isAxHidden || node.inert))) return
    if (node.children.isEmpty()) {
        if (node.text.isNotEmpty()) visit(node)
        return
    }
    for (id in node.children) nodes[id]?.let { textRuns(it, accessible, visit) }
}

internal fun SceneState.paragraphText(node: SceneNode): String =
    if (node.children.isEmpty()) node.text
    else buildString { textRuns(node, accessible = true) { append(it.text) } }

internal fun SceneNode.paragraphInk(inherited: Int): Int = if (hasTextColor) textColor else inherited

internal fun CanvasPrimitives.drawParagraph(canvas: Canvas, scene: SceneState, node: SceneNode, width: Float, ink: Int) {
    val color = node.paragraphInk(ink)
    obtainLayout(node, width, color) {
        val text = SpannableStringBuilder()
        scene.textRuns(node, accessible = false) { run ->
            val paint = measurer.drawPaintFor(
                run.fontSize, run.fontWeight, run.fontFamily, run.italic, run.tabularNums,
                run.paragraphInk(color),
            )
            text.append(node.layoutText(run.text), InlineStyle(paint, (run.textFlags shr 2) and 3), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        text
    }.draw(canvas)
}
