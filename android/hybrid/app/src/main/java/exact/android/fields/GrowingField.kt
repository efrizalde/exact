package exact.android

import android.content.Context
import android.text.Spannable
import android.text.SpannableString
import android.text.Spanned
import android.text.style.LineHeightSpan
import android.view.Gravity
import android.view.View
import kotlin.math.ceil
import kotlin.math.roundToInt

internal const val EXACT_FIELD_SIZING_ENABLED: Boolean = true
internal const val CONTENT_SIZING_BIT: Int = 1 shl 19

internal val SceneNode.growsWithContent: Boolean
    get() = isFieldMultiline && ((fieldHints?.traits ?: 0) and CONTENT_SIZING_BIT) != 0

/**
 * Scroll-enablement and clamped vertical scroll-offset decision for a content-sized `EditText`
 * (`LLP 1245.001` D3). Pure and host-testable on the JVM.
 */
internal data class GrowingScrollDecision(
    val allowVerticalScroll: Boolean,
    val clampedScrollY: Int,
)

/**
 * Decide whether a content-sized `EditText` overflows its available inner height by more than
 * [tolerancePx] (1 physical pixel by default), and compute the clamped `scrollY` (resetting to 0
 * whenever content fits within bounds so shrink/clear leaves no residual offset).
 *
 * When an explicit [explicitLineHeightPx] is active and smaller than the font's natural height,
 * Android `DynamicLayout` omits the negative line-spacing add on the last line, making
 * [contentHeightPx] taller than `lineCount * explicitLineHeightPx` even when the field is not
 * capped. Clamping the overflow check with `ceil(lineCount * explicitLineHeightPx)` keeps
 * uncapped tight-line-height fields non-scrolling while still allowing full scroll reach once
 * genuinely capped by `max-height`.
 */
internal fun decideGrowingScroll(
    contentHeightPx: Int,
    viewHeightPx: Int,
    paddingTopPx: Int,
    paddingBottomPx: Int,
    currentScrollY: Int,
    lineCount: Int = 0,
    explicitLineHeightPx: Float = 0f,
    tolerancePx: Int = 1,
): GrowingScrollDecision {
    val availableHeightPx = (viewHeightPx - paddingTopPx - paddingBottomPx).coerceAtLeast(0)
    val effectiveContentHeightPx = if (explicitLineHeightPx > 0f && lineCount > 0) {
        minOf(contentHeightPx, ceil(lineCount * explicitLineHeightPx).toInt())
    } else {
        contentHeightPx
    }
    val overflowPx = effectiveContentHeightPx - availableHeightPx
    if (overflowPx <= tolerancePx) {
        return GrowingScrollDecision(allowVerticalScroll = false, clampedScrollY = 0)
    }
    val maxScrollPx = (contentHeightPx - availableHeightPx).coerceAtLeast(overflowPx)
    return GrowingScrollDecision(
        allowVerticalScroll = true,
        clampedScrollY = currentScrollY.coerceIn(0, maxScrollPx),
    )
}

/**
 * Pin `TextView` line-metric flags to match `TextMeasurer`'s `StaticLayout` (`Native.kt`):
 * disable font padding, fallback-script line spacing, and Android 15+ elegant text height so
 * fallback scripts (such as Thai) and emoji never expand `DynamicLayout` past the measured box.
 */
internal fun applyGrowingTextMetricFlags(
    setIncludeFontPadding: (Boolean) -> Unit,
    setFallbackLineSpacing: (Boolean) -> Unit,
    setElegantTextHeight: (Boolean) -> Unit,
) {
    setIncludeFontPadding(false)
    setFallbackLineSpacing(false)
    setElegantTextHeight(false)
}

/**
 * Compute Android `TextView.setLineSpacing(add, 1f)` line-spacing delta matching
 * `TextMeasurer.measureLines` (`Native.kt`, `P11`).
 */
internal fun computeLineSpacingAddPx(
    lineHeightDp: Float,
    density: Float,
    naturalLinePx: Int,
): Float {
    if (lineHeightDp <= 0f || density <= 0f || naturalLinePx <= 0) return 0f
    return ((lineHeightDp * density).roundToInt() - naturalLinePx).toFloat()
}

/**
 * Return the target pixel line height for `LineHeightSpan.Standard` when an explicit [lineHeightDp]
 * is tighter than the font's natural height (`ascent..descent`), or `0` when normal `setLineSpacing`
 * applies. Using `LineHeightSpan.Standard` for tight line heights distributes the reduction across
 * ascent and descent on every line (including the last line) so last-line descenders are not clipped
 * by `TextView`'s content box.
 */
internal fun resolveTightLineHeightPx(
    lineHeightDp: Float,
    density: Float,
    naturalLinePx: Int,
): Int {
    val addPx = computeLineSpacingAddPx(lineHeightDp, density, naturalLinePx)
    if (addPx >= 0f) return 0
    return (lineHeightDp * density).roundToInt().coerceAtLeast(1)
}

/**
 * Decide whether `EditText.hint` needs updating for a content-sized tight line height (`LLP 1245.001` D3).
 *
 * Returns a new `CharSequence` when `setHint` should be called, or `null` when [currentHint] already
 * matches the target state. When [contentSized] is true and [tightPx] > 0 on a non-empty [placeholder],
 * [buildSpanned] wraps [placeholder] with `LineHeightSpan.Standard(tightPx)`; leaving tight line-height
 * or exiting content-sizing restores the plain `String` [placeholder].
 */
internal fun resolveGrowingHintUpdate(
    placeholder: String,
    contentSized: Boolean,
    tightPx: Int,
    appliedTightHintPx: Int,
    appliedTightHintText: String?,
    currentHint: CharSequence?,
    currentHintIsSpanned: Boolean,
    buildSpanned: (String, Int) -> CharSequence,
): CharSequence? {
    if (contentSized && tightPx > 0 && placeholder.isNotEmpty()) {
        if (appliedTightHintPx == tightPx &&
            appliedTightHintText == placeholder &&
            currentHintIsSpanned &&
            currentHint?.toString() == placeholder
        ) {
            return null
        }
        return buildSpanned(placeholder, tightPx)
    }
    if ((appliedTightHintPx != 0 || currentHintIsSpanned) &&
        (currentHintIsSpanned || currentHint?.toString() != placeholder)
    ) {
        return placeholder
    }
    return null
}

/**
 * `EditText` subclass compiled only when the plan declares `field-sizing="content"` (`P9`).
 * Layout owns the frame; this view aligns padding, line height, and internal scroll handoff
 * without ever writing bounds back into layout (`LLP 1245.001` D2–D3).
 */
internal class GrowingEditText(context: Context) : ExactFieldHost.ExactEditText(context) {
    var contentSized: Boolean = false
    var allowVerticalScroll: Boolean = false
    var appliedLineHeight: Float = -1f
    var appliedDensity: Float = 0f
    var appliedFontSize: Float = -1f
    var appliedTypeface: Long = -1L
    var appliedTextAlign: Int = -1
    var savedFallbackLineSpacing: Boolean = true
    var savedElegantTextHeight: Boolean = false
    var tightLineHeightPx: Int = 0
    var tightLineHeightSpan: LineHeightSpan.Standard? = null
    var tightHintPx: Int = 0
    var tightHintText: String? = null

    internal fun ensureTightLineHeightSpan() {
        val span = tightLineHeightSpan ?: return
        val editable = text as? Spannable ?: return
        val len = editable.length
        if (editable.getSpanStart(span) != 0 || editable.getSpanEnd(span) != len) {
            editable.setSpan(span, 0, len, Spanned.SPAN_INCLUSIVE_INCLUSIVE)
        }
    }

    internal fun clearTightLineHeightSpan() {
        val span = tightLineHeightSpan
        if (span != null) {
            (text as? Spannable)?.removeSpan(span)
            tightLineHeightSpan = null
        }
        tightLineHeightPx = 0
    }

    internal fun syncTightHint(placeholder: String, contentSized: Boolean, tightPx: Int) {
        val current = hint
        val next = resolveGrowingHintUpdate(
            placeholder = placeholder,
            contentSized = contentSized,
            tightPx = tightPx,
            appliedTightHintPx = tightHintPx,
            appliedTightHintText = tightHintText,
            currentHint = current,
            currentHintIsSpanned = current is Spanned,
        ) { text, px ->
            val span = tightLineHeightSpan?.takeIf { tightLineHeightPx == px }
                ?: LineHeightSpan.Standard(px)
            SpannableString(text).apply {
                setSpan(span, 0, text.length, Spanned.SPAN_INCLUSIVE_INCLUSIVE)
            }
        }
        if (contentSized && tightPx > 0 && placeholder.isNotEmpty()) {
            tightHintPx = tightPx
            tightHintText = placeholder
        } else {
            tightHintPx = 0
            tightHintText = null
        }
        if (next != null) {
            hint = next
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        if (contentSized) refreshScrollState()
    }

    override fun onTextChanged(
        text: CharSequence?,
        start: Int,
        lengthBefore: Int,
        lengthAfter: Int,
    ) {
        super.onTextChanged(text, start, lengthBefore, lengthAfter)
        if (contentSized) {
            ensureTightLineHeightSpan()
            refreshScrollState()
        }
    }

    override fun scrollTo(x: Int, y: Int) {
        if (contentSized && !allowVerticalScroll && y != 0) {
            super.scrollTo(x, 0)
            return
        }
        super.scrollTo(x, y)
    }

    override fun canScrollVertically(direction: Int): Boolean {
        if (contentSized && !allowVerticalScroll) return false
        return super.canScrollVertically(direction)
    }

    internal fun refreshScrollState() {
        val textLayout = layout ?: return
        val explicitLineHeightPx = if (appliedLineHeight > 0f && appliedDensity > 0f) {
            appliedLineHeight * appliedDensity
        } else {
            0f
        }
        val decision = decideGrowingScroll(
            contentHeightPx = textLayout.height,
            viewHeightPx = height,
            paddingTopPx = extendedPaddingTop,
            paddingBottomPx = extendedPaddingBottom,
            currentScrollY = scrollY,
            lineCount = textLayout.lineCount,
            explicitLineHeightPx = explicitLineHeightPx,
        )
        allowVerticalScroll = decision.allowVerticalScroll
        if (isVerticalScrollBarEnabled != decision.allowVerticalScroll) {
            isVerticalScrollBarEnabled = decision.allowVerticalScroll
        }
        val targetOverScroll = if (decision.allowVerticalScroll) {
            View.OVER_SCROLL_IF_CONTENT_SCROLLS
        } else {
            View.OVER_SCROLL_NEVER
        }
        if (overScrollMode != targetOverScroll) {
            overScrollMode = targetOverScroll
        }
        if (scrollY != decision.clampedScrollY) {
            super.scrollTo(scrollX, decision.clampedScrollY)
        }
    }
}

internal fun syncGrowingField(
    node: SceneNode,
    growing: GrowingEditText,
    density: Float,
) {
    if (!node.growsWithContent) {
        if (growing.contentSized) {
            growing.contentSized = false
            growing.allowVerticalScroll = false
            growing.appliedLineHeight = -1f
            growing.appliedDensity = 0f
            growing.appliedFontSize = -1f
            growing.appliedTypeface = -1L
            growing.appliedTextAlign = -1
            growing.isFallbackLineSpacing = growing.savedFallbackLineSpacing
            growing.isElegantTextHeight = growing.savedElegantTextHeight
            growing.clearTightLineHeightSpan()
            growing.syncTightHint(node.placeholder, contentSized = false, tightPx = 0)
            growing.setLineSpacing(0f, 1f)
            growing.isVerticalScrollBarEnabled = node.isFieldMultiline
            growing.overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
            growing.gravity = if (node.isFieldMultiline) {
                Gravity.TOP or Gravity.START
            } else {
                Gravity.CENTER_VERTICAL or Gravity.START
            }
        }
        return
    }
    val wasContentSized = growing.contentSized
    growing.contentSized = true
    if (!wasContentSized) {
        growing.savedFallbackLineSpacing = growing.isFallbackLineSpacing
        growing.savedElegantTextHeight = growing.isElegantTextHeight
    }
    if (!wasContentSized ||
        growing.includeFontPadding ||
        growing.isFallbackLineSpacing ||
        growing.isElegantTextHeight
    ) {
        applyGrowingTextMetricFlags(
            setIncludeFontPadding = { growing.includeFontPadding = it },
            setFallbackLineSpacing = { growing.isFallbackLineSpacing = it },
            setElegantTextHeight = { growing.isElegantTextHeight = it },
        )
    }
    val horiz = when (node.textAlign) {
        1 -> Gravity.CENTER_HORIZONTAL
        2 -> Gravity.END
        else -> Gravity.START
    }
    val targetGravity = Gravity.TOP or horiz
    if (!wasContentSized || growing.appliedTextAlign != node.textAlign || growing.gravity != targetGravity) {
        growing.appliedTextAlign = node.textAlign
        growing.gravity = targetGravity
    }
    val fSize = if (node.fontSize > 0f) node.fontSize else 14f
    val face = typefaceKey(node.fontFamily, if (node.fontWeight > 0) node.fontWeight else 400, node.italic)
    if (!wasContentSized ||
        growing.appliedDensity != density ||
        growing.appliedLineHeight != node.lineHeight ||
        growing.appliedFontSize != fSize ||
        growing.appliedTypeface != face
    ) {
        growing.appliedDensity = density
        growing.appliedLineHeight = node.lineHeight
        growing.appliedFontSize = fSize
        growing.appliedTypeface = face
        val natural = growing.paint.getFontMetricsInt(null)
        val tightPx = resolveTightLineHeightPx(node.lineHeight, density, natural)
        if (tightPx > 0) {
            growing.setLineSpacing(0f, 1f)
            if (growing.tightLineHeightPx != tightPx || growing.tightLineHeightSpan == null) {
                growing.clearTightLineHeightSpan()
                growing.tightLineHeightPx = tightPx
                growing.tightLineHeightSpan = LineHeightSpan.Standard(tightPx)
            }
        } else {
            growing.clearTightLineHeightSpan()
            val addPx = computeLineSpacingAddPx(node.lineHeight, density, natural)
            growing.setLineSpacing(addPx, 1f)
        }
    }
    growing.ensureTightLineHeightSpan()
    growing.syncTightHint(node.placeholder, contentSized = true, tightPx = growing.tightLineHeightPx)
    growing.refreshScrollState()
}

internal fun textareaLineLimit(edit: GrowingEditText, innerHeight: Int): Int {
    val pitch = if (edit.contentSized) edit.appliedLineHeight * edit.appliedDensity else 0f
    return growingLineLimit(innerHeight, edit.lineHeight, pitch)
}

internal fun growingLineLimit(innerHeight: Int, lineHeight: Int, pitch: Float): Int {
    // The frame and its opposing insets round separately. Use the same tolerance as scrolling.
    val fits = if (pitch > 0f) innerHeight + 1 >= (2 * pitch).roundToInt() else innerHeight >= 2 * lineHeight
    return if (fits) Int.MAX_VALUE else 1
}
