package exact.android

internal fun testGrowingFieldSizing() {
    val editor = SceneNode(1)
    val faces = mutableListOf<Long>()
    var previous = typefaceKey(0, 400, false)
    for (weight in listOf(700, 400, 400)) {
        editor.fontWeight = weight
        previous = editor.syncFieldTypeface(previous) { family, w, italic ->
            faces.add(typefaceKey(family, w, italic))
        }
    }
    requireHybridEquals(
        listOf(typefaceKey(0, 700, false), typefaceKey(0, 400, false)),
        faces,
        "a reused field restores regular type before measuring line spacing",
    )

    requireHybridEquals(true, EXACT_FIELD_SIZING_ENABLED, "full build enables growing fields")

    // 1. Scroll enablement: single line and 1px rounding fit without scroll; overflow above 1px enables scroll;
    //    shrink clamps scrollY while capped and clears scrollY to 0 when back within bounds.
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = false, clampedScrollY = 0),
        decideGrowingScroll(contentHeightPx = 60, viewHeightPx = 84, paddingTopPx = 12, paddingBottomPx = 12, currentScrollY = 0),
        "single/fit growing field disables vertical scroll",
    )
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = false, clampedScrollY = 0),
        decideGrowingScroll(contentHeightPx = 61, viewHeightPx = 84, paddingTopPx = 12, paddingBottomPx = 12, currentScrollY = 5),
        "1px rounding tolerance keeps scroll off and clears residual offset",
    )
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = true, clampedScrollY = 20),
        decideGrowingScroll(contentHeightPx = 160, viewHeightPx = 120, paddingTopPx = 12, paddingBottomPx = 12, currentScrollY = 20),
        "capped max-height overflow enables internal scroll",
    )
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = true, clampedScrollY = 14),
        decideGrowingScroll(contentHeightPx = 110, viewHeightPx = 120, paddingTopPx = 12, paddingBottomPx = 12, currentScrollY = 48),
        "partial shrink while capped clamps scrollY to remaining overflow",
    )
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = false, clampedScrollY = 0),
        decideGrowingScroll(contentHeightPx = 40, viewHeightPx = 64, paddingTopPx = 12, paddingBottomPx = 12, currentScrollY = 64),
        "clear/send back to single line disables scroll and clears scrollY",
    )
    // Tight line-height below natural font height (font-size=16, line-height=16px at 420dpi -> 42px/line,
    // natural ~49px): DynamicLayout skips the negative spacing add on the last line so 3 uncapped lines
    // report 133px inside a 126px inner box; uncapped must NOT enable internal scroll, while 4 lines
    // capped at 3 lines (175px) must enable scroll and allow reaching the bottom (49px).
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = false, clampedScrollY = 0),
        decideGrowingScroll(
            contentHeightPx = 133,
            viewHeightPx = 150,
            paddingTopPx = 12,
            paddingBottomPx = 12,
            currentScrollY = 7,
            lineCount = 3,
            explicitLineHeightPx = 42f,
        ),
        "tight line-height below natural font height does not scroll when uncapped",
    )
    requireHybridEquals(
        GrowingScrollDecision(allowVerticalScroll = true, clampedScrollY = 49),
        decideGrowingScroll(
            contentHeightPx = 175,
            viewHeightPx = 150,
            paddingTopPx = 12,
            paddingBottomPx = 12,
            currentScrollY = 80,
            lineCount = 4,
            explicitLineHeightPx = 42f,
        ),
        "tight line-height capped by max-height enables scroll and reaches DynamicLayout bottom",
    )

    // TextView metric flags pinned to match TextMeasurer (no font padding, fallback line spacing, or elegant height).
    var fontPadding = true
    var fallbackSpacing = true
    var elegantHeight = true
    applyGrowingTextMetricFlags(
        setIncludeFontPadding = { fontPadding = it },
        setFallbackLineSpacing = { fallbackSpacing = it },
        setElegantTextHeight = { elegantHeight = it },
    )
    requireHybridEquals(
        listOf(false, false, false),
        listOf(fontPadding, fallbackSpacing, elegantHeight),
        "growing EditText disables font padding, fallback line spacing, and elegant text height",
    )

    // The scene rounds the whole two-line box once, including at a fractional density.
    requireHybridEquals(Int.MAX_VALUE, growingLineLimit(24, 18, 12f), "two tight lines fit")
    requireHybridEquals(Int.MAX_VALUE, growingLineLimit(105, 53, 52.5f), "two lines fit at 420 dpi")
    requireHybridEquals(Int.MAX_VALUE, growingLineLimit(94, 49, 47.25f), "rounded padding leaves two 47 px lines")
    requireHybridEquals(1, growingLineLimit(30, 20, 20f), "a capped field hides a partial line")
    requireHybridEquals(1, growingLineLimit(24, 18, 0f), "a fixed field keeps its natural pitch")
    requireHybridEquals(4f, computeLineSpacingAddPx(20f, 2.625f, 49), "line spacing uses whole pixel advances")
    requireHybridEquals(
        12f,
        computeLineSpacingAddPx(lineHeightDp = 20f, density = 2f, naturalLinePx = 28),
        "explicit line-height delta matches StaticLayout line spacing",
    )
    requireHybridEquals(
        0f,
        computeLineSpacingAddPx(lineHeightDp = 0f, density = 2f, naturalLinePx = 28),
        "unset line-height resets line spacing delta to zero",
    )
    requireHybridEquals(
        42,
        resolveTightLineHeightPx(lineHeightDp = 16f, density = 2.625f, naturalLinePx = 49),
        "tight line-height below natural font height selects LineHeightSpan.Standard target px",
    )
    requireHybridEquals(
        0,
        resolveTightLineHeightPx(lineHeightDp = 20f, density = 2.625f, naturalLinePx = 49),
        "generous line-height keeps standard setLineSpacing path",
    )
    requireHybridEquals(
        0,
        resolveTightLineHeightPx(lineHeightDp = 0f, density = 2.625f, naturalLinePx = 49),
        "unset line-height keeps standard setLineSpacing path",
    )
    // Tight placeholder wrapping: applies LineHeightSpan.Standard(tightPx) when tight, stays no-op at
    // steady state, re-applies on hint/tightPx change or plain overwrite, and restores plain String on exit.
    class FakeSpannedHint(private val text: String, val tightPx: Int) : CharSequence by text {
        override fun toString(): String = text
    }
    val wrapHint: (String, Int) -> CharSequence = { text, px -> FakeSpannedHint(text, px) }
    requireHybridEquals(
        null,
        resolveGrowingHintUpdate("joggy gyp", true, 0, 0, null, "joggy gyp", false, wrapHint),
        "non-tight content-sized field leaves plain hint untouched",
    )
    val tight1 = resolveGrowingHintUpdate("joggy gyp", true, 42, 0, null, "joggy gyp", false, wrapHint)
    requireHybridEquals(true, tight1 is FakeSpannedHint && tight1.tightPx == 42 && tight1.toString() == "joggy gyp", "tight line-height wraps non-empty placeholder")
    requireHybridEquals(
        null,
        resolveGrowingHintUpdate("joggy gyp", true, 42, 42, "joggy gyp", tight1, true, wrapHint),
        "steady-state tight placeholder does not trigger redundant setHint",
    )
    val tightChanged = resolveGrowingHintUpdate("joggy gyp joggy gyp", true, 42, 42, "joggy gyp", "joggy gyp joggy gyp", false, wrapHint)
    requireHybridEquals(true, tightChanged is FakeSpannedHint && tightChanged.tightPx == 42 && tightChanged.toString() == "joggy gyp joggy gyp", "placeholder change while tight re-applies span")
    val tightResized = resolveGrowingHintUpdate("joggy gyp joggy gyp", true, 47, 42, "joggy gyp joggy gyp", tightChanged, true, wrapHint)
    requireHybridEquals(true, tightResized is FakeSpannedHint && tightResized.tightPx == 47 && tightResized.toString() == "joggy gyp joggy gyp", "tightPx change (16px -> 18px) updates hint span")
    val tightRewrapped = resolveGrowingHintUpdate("joggy gyp joggy gyp", true, 47, 47, "joggy gyp joggy gyp", "joggy gyp joggy gyp", false, wrapHint)
    requireHybridEquals(true, tightRewrapped is FakeSpannedHint && tightRewrapped.tightPx == 47, "plain hint overwrite while tight re-applies span")
    val leaveTight = resolveGrowingHintUpdate("joggy gyp joggy gyp", true, 0, 47, "joggy gyp joggy gyp", tightRewrapped, true, wrapHint)
    requireHybridEquals(true, leaveTight is String && leaveTight == "joggy gyp joggy gyp", "leaving tight line-height restores plain String hint")
    val exitContentSized = resolveGrowingHintUpdate("joggy gyp", false, 0, 42, "joggy gyp", tight1, true, wrapHint)
    requireHybridEquals(true, exitContentSized is String && exitContentSized == "joggy gyp", "exiting content-sizing restores plain String hint")
    requireHybridEquals(
        null,
        resolveGrowingHintUpdate("", true, 42, 0, null, "", false, wrapHint),
        "empty placeholder while tight does not wrap",
    )
    requireHybridEquals(
        "",
        resolveGrowingHintUpdate("", true, 42, 42, "joggy gyp", tight1, true, wrapHint),
        "clearing spanned placeholder while tight restores plain empty String",
    )
}
