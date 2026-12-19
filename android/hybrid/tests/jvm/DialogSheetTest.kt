package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

internal fun testDialogSheetDetentsAndGrabber() {
    // 1. Detent grammar parsing parity with kernel/schema/src/detents.rs.
    requireHybridEquals(listOf(SheetDetent.FitContent), parseSheetDetents(""), "empty detents")
    requireHybridEquals(listOf(SheetDetent.Medium), parseSheetDetents("medium"), "medium")
    requireHybridEquals(listOf(SheetDetent.Large), parseSheetDetents("large"), "large")
    requireHybridEquals(
        listOf(SheetDetent.Medium, SheetDetent.Large),
        parseSheetDetents("  medium   large  "),
        "medium large with spaces",
    )
    requireHybridEquals(
        listOf(SheetDetent.FitContent, SheetDetent.Large),
        parseSheetDetents("fit-content large"),
        "fit-content large",
    )
    requireHybridEquals(
        listOf(SheetDetent.Fraction(20.0), SheetDetent.Medium, SheetDetent.Fraction(100.0)),
        parseSheetDetents("20% medium 100%"),
        "percentage detents with medium and 100%",
    )
    requireHybridEquals(
        listOf(SheetDetent.Points(128.5), SheetDetent.Points(300.0), SheetDetent.Large),
        parseSheetDetents("128.5 300 large"),
        "point detents ascending before large",
    )
    for (bad in listOf(
        "medium, large",
        "300px",
        "300pt",
        "large medium",
        "0%",
        "101%",
        "fit-content medium",
        "300 45% large",
        "medium 300",
        "500 300",
        "50% medium",
        "100% large",
        "-1",
        "NaN",
        "Infinity",
        "100d",
        "\t300",
    )) {
        requireThrows("invalid detent `$bad`") { parseSheetDetents(bad) }
    }

    // 2. Height stop resolution across named, percentage, point, and fit-content detents.
    requireHybridEquals(400, resolveDetentHeightPx(SheetDetent.Medium, 120f, 800, 2f), "medium 50%")
    requireHybridEquals(800, resolveDetentHeightPx(SheetDetent.Large, 120f, 800, 2f), "large 100%")
    requireHybridEquals(360, resolveDetentHeightPx(SheetDetent.Fraction(45.0), 120f, 800, 2f), "45% height")
    requireHybridEquals(480, resolveDetentHeightPx(SheetDetent.Points(240.0), 120f, 800, 2f), "240dp @ 2x")
    requireHybridEquals(800, resolveDetentHeightPx(SheetDetent.Points(600.0), 120f, 800, 2f), "clamped point height")
    requireHybridEquals(240, resolveDetentHeightPx(SheetDetent.FitContent, 120f, 800, 2f), "measured fit-content")
    requireHybridEquals(
        400,
        resolveDetentHeightPx(SheetDetent.FitContent, 0f, 800, 2f, implicitDefault = true),
        "unmeasured implicit fit-content fallback",
    )
    requireHybridEquals(
        800,
        resolveDetentHeightPx(SheetDetent.FitContent, 0f, 800, 2f, implicitDefault = false),
        "unmeasured explicit fit-content fallback",
    )

    // 3. All 3 grabber modes (auto=0, visible=1, hidden=2).
    requireHybridEquals(false, isGrabberVisible(GRABBER_AUTO, 1), "auto hidden for 1 detent")
    requireHybridEquals(true, isGrabberVisible(GRABBER_AUTO, 2), "auto visible for 2 detents")
    requireHybridEquals(true, isGrabberVisible(GRABBER_VISIBLE, 1), "visible forced for 1 detent")
    requireHybridEquals(true, isGrabberVisible(GRABBER_VISIBLE, 2), "visible forced for 2 detents")
    requireHybridEquals(false, isGrabberVisible(GRABBER_HIDDEN, 1), "hidden forced for 1 detent")
    requireHybridEquals(false, isGrabberVisible(GRABBER_HIDDEN, 2), "hidden forced for 2 detents")
    requireHybridEquals(0x660F172A, grabberPillArgb(0xFF0F172A.toInt()), "grabber pill alpha tint")

    // 4. Dynamic binding updates while open preserve user selection when possible and update grabber.
    val state = SheetDetentState()
    requireHybridEquals(true, state.sync("medium large", GRABBER_AUTO), "initial sync")
    requireHybridEquals(0, state.selectedIndex, "opens at shortest stop")
    requireHybridEquals(true, state.grabberVisible, "auto grabber on 2 stops")
    requireHybridEquals(400, state.currentHeightPx(120f, 800, 2f), "initial medium height")

    requireHybridEquals(true, state.cycleNext(intArrayOf(400, 800)), "cycle to large")
    requireHybridEquals(1, state.selectedIndex, "selected large")
    requireHybridEquals(800, state.currentHeightPx(120f, 800, 2f), "large height")

    // Unrelated revision keeps user-selected stop.
    requireHybridEquals(false, state.sync("medium large", GRABBER_AUTO), "unchanged sync is no-op")
    requireHybridEquals(1, state.selectedIndex, "unrelated revision keeps large")

    // Switching to another detent list containing `large` keeps `large`.
    requireHybridEquals(true, state.sync("300 large", GRABBER_HIDDEN), "dynamic detent + grabber hidden")
    requireHybridEquals(1, state.selectedIndex, "large preserved across detent change")
    requireHybridEquals(false, state.grabberVisible, "hidden grabber hides pill")

    // Switching to a single-stop detent without `large` resets cleanly to index 0.
    requireHybridEquals(true, state.sync("240", GRABBER_VISIBLE), "dynamic switch to 240 + visible grabber")
    requireHybridEquals(0, state.selectedIndex, "reset to index 0 when prior detent disappears")
    requireHybridEquals(480, state.currentHeightPx(120f, 800, 2f), "240dp @ 2x height")
    requireHybridEquals(true, state.grabberVisible, "visible grabber shown on single stop")
    requireHybridEquals(false, state.cycleNext(intArrayOf(480)), "single-stop cycleNext is no-op")

    // 5. Drag clamping and release settlement (nearest stop, fling up/down, dismiss gating).
    state.sync("medium large", GRABBER_AUTO)
    val stops = state.resolveStopsPx(120f, 800, 2f)
    requireHybridEquals(listOf(400, 800), stops.toList(), "resolved stops")
    requireHybridEquals(1, state.settleDrag(650, stops, 0f, 2f, canDismiss = true), "nearest snaps to large")
    requireHybridEquals(0, state.settleDrag(550, stops, 0f, 2f, canDismiss = true), "nearest snaps to medium")
    requireHybridEquals(1, state.settleDrag(440, stops, -2400f, 2f, canDismiss = true), "fast fling up selects large")
    requireHybridEquals(0, state.settleDrag(760, stops, 2400f, 2f, canDismiss = true), "fast fling down selects medium")
    requireHybridEquals(-1, state.settleDrag(180, stops, 0f, 2f, canDismiss = true), "drag below threshold dismisses when closedby=any")
    requireHybridEquals(0, state.settleDrag(180, stops, 0f, 2f, canDismiss = false), "non-dismissible sheet snaps back to min stop")
    requireHybridTrue(clampDragHeightPx(100, stops, canDismiss = false, availHeightPx = 800, density = 2f) >= 328) {
        "non-dismissible drag resists below min stop"
    }
    requireHybridEquals(100, clampDragHeightPx(100, stops, canDismiss = true, availHeightPx = 800, density = 2f), "dismissible drag tracks down")
    val smallStops = state.resolveStopsPx(120f, 48, 2f)
    val smallHeight = clampDragHeightPx(10, smallStops, true, 48, 2f)
    requireHybridEquals(10, smallHeight, "small viewport keeps a valid drag range")
    requireHybridEquals(-1, state.settleDrag(smallHeight, smallStops, 0f, 2f, true), "short sheet can still dismiss")
    requireHybridEquals(10, clampDragHeightPx(10, intArrayOf(24, 800), true, 800, 2f), "dragging down cannot enlarge a short sheet")

    // A keyboard or a rotation can make fit-content and large coincide.
    val capped = SheetDetentState().apply { sync("fit-content large", GRABBER_AUTO) }
    capped.selectIndex(1)
    val stopsAtCap = capped.resolveStopsPx(400f, 800, 2f)
    requireHybridEquals(listOf(800, 800), stopsAtCap.toList(), "fit-content reaches large")
    requireHybridEquals(false, capped.canCycle(400f, 800, 2f), "no handle action for a single height")
    requireHybridEquals(false, capped.cycleNext(stopsAtCap), "tap keeps the selected stop")
    for (velocity in listOf(0f, -2400f, 2400f)) {
        requireHybridEquals(1, capped.settleDrag(790, stopsAtCap, velocity, 2f, true), "release at $velocity keeps large")
    }
    requireHybridEquals(-1, capped.settleDrag(400, stopsAtCap, 0f, 2f, true), "dismissal still works")
    requireHybridEquals(2000, capped.currentHeightPx(400f, 2000, 2f), "large regains full height")
    requireHybridEquals(true, capped.canCycle(400f, 2000, 2f), "handle action returns with space")
    requireHybridEquals(true, capped.cycleNext(capped.resolveStopsPx(400f, 2000, 2f)), "wrap to fit-content")
    requireHybridEquals(0, capped.selectedIndex, "fit-content selected")

    capped.sync("100 400 large", GRABBER_AUTO)
    capped.selectIndex(1)
    val partial = capped.resolveStopsPx(400f, 800, 2f)
    requireHybridEquals(true, capped.cycleNext(partial), "skip equal heights")
    requireHybridEquals(0, capped.selectedIndex, "wrap to the next distinct height")

    // 6. EXDG dialog tail decode round-trip and fail-closed validation.
    fun encodeExdg(grabber: Int, title: String, detents: String): ByteBuffer {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        fun putStr(s: String) {
            val raw = s.toByteArray(Charsets.UTF_8)
            buf.putInt(raw.size)
            buf.put(raw)
        }
        buf.putInt(ExactDialogHost.DIALOG_TAIL_MAGIC)
        buf.putInt(1) // count
        buf.putInt(42) // node
        buf.putInt(7) // generation
        buf.put(1.toByte()) // kind = sheet
        buf.put(1.toByte()) // commanded
        buf.put(2.toByte()) // closedby = any
        buf.put(1.toByte()) // open
        buf.put(grabber.toByte())
        putStr(title)
        putStr(detents)
        putStr("") // message
        buf.putInt(0) // actions
        buf.putInt(1) // open stack count
        buf.putInt(42)
        buf.flip()
        return buf
    }
    val decoded = ExactDialogHost.decodeTail(encodeExdg(GRABBER_VISIBLE, "", "45% large"))
    requireHybridTrue(decoded != null && decoded.first.size == 1) { "valid EXDG decodes" }
    val spec = decoded!!.first[0]
    requireHybridEquals(GRABBER_VISIBLE, spec.grabber, "decoded grabber")
    requireHybridEquals("45% large", spec.detents, "decoded detents")
    requireHybridEquals(listOf(42), decoded.second, "decoded open stack")
    requireThrows("invalid EXDG grabber") { ExactDialogHost.decodeTail(encodeExdg(3, "", "large")) }
    requireThrows("invalid EXDG detents") { ExactDialogHost.decodeTail(encodeExdg(0, "", "large medium")) }

    // 7. First-show available height subtracts system-bar insets before backdrop layout and resyncs on layout change.
    // Android 16 repro: 1080x2424 display, 142px status bar + 63px nav bar -> 2219px available.
    val preLayoutAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 0,
        backdropPaddingTopPx = 0,
        backdropPaddingBottomPx = 0,
        hostHeightPx = 2424,
        hostInsetTopPx = 142,
        hostInsetBottomPx = 63,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, preLayoutAvailH, "first-show height excludes system bars before backdrop layout")
    val largeState = SheetDetentState().apply { sync("large", GRABBER_VISIBLE) }
    requireHybridEquals(2219, largeState.currentHeightPx(200f, preLayoutAvailH, 2.625f), "first-show large fits available area")
    val medLargeState = SheetDetentState().apply { sync("medium large", GRABBER_AUTO) }
    requireHybridEquals(1110, medLargeState.currentHeightPx(200f, preLayoutAvailH, 2.625f), "first-show medium resolves against available area")

    val coldStartAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 0,
        backdropPaddingTopPx = 0,
        backdropPaddingBottomPx = 0,
        hostHeightPx = 0,
        hostInsetTopPx = 142,
        hostInsetBottomPx = 63,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, coldStartAvailH, "cold-start display fallback still subtracts insets")

    val laidOutAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 2424,
        backdropPaddingTopPx = 142,
        backdropPaddingBottomPx = 63,
        hostHeightPx = 2424,
        hostInsetTopPx = 0,
        hostInsetBottomPx = 0,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, laidOutAvailH, "laid-out backdrop uses own padded height")
    requireHybridEquals(true, shouldResyncSheetAfterLayout(1080, 2219, 1080, 2424), "layout delivery after fallback triggers resync")
    requireHybridEquals(false, shouldResyncSheetAfterLayout(1080, 2219, 1080, 2219), "settled layout avoids relayout loop")
    val imeAvailH = resolveSheetAvailableHeightPx(2424, 142, 800, 2424, 142, 63, 2424)
    requireHybridEquals(1482, imeAvailH, "IME bottom padding shrinks available sheet height")
    requireHybridEquals(true, shouldResyncSheetAfterLayout(1080, imeAvailH, 1080, 2219), "IME change triggers resync")
    requireHybridEquals(
        980,
        resolveSheetAvailableWidthPx(0, 0, 0, 1080, 40, 60, 1080),
        "first-show width excludes horizontal system bars",
    )

    // 8. Scene revision updating sheet height cancels an in-flight settle animator.
    val settleAnim = SheetSettleAnimationController()
    requireHybridEquals(false, settleAnim.begin(400, 800, animatorsEnabled = false), "reduced motion settles immediately")
    requireHybridEquals(false, settleAnim.isAnimating, "no animator under reduced motion")
    requireHybridEquals(true, settleAnim.begin(400, 800, animatorsEnabled = true), "settle animator begins")
    requireHybridEquals(true, settleAnim.isAnimatingTo(800), "animator targets 800")
    requireHybridEquals(
        false,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 800, detentsChanged = false, isDragging = false),
        "unrelated scene revision with same target preserves running animator",
    )
    requireHybridEquals(
        true,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 650, detentsChanged = false, isDragging = false),
        "scene revision changing target height cancels in-flight settle animator",
    )
    requireHybridEquals(true, settleAnim.cancel(), "cancel reports active animator")
    requireHybridEquals(false, settleAnim.isAnimating, "animator stopped after cancel")
    requireHybridEquals(true, settleAnim.begin(650, 800, animatorsEnabled = true), "restart settle animator")
    requireHybridEquals(
        true,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 800, detentsChanged = true, isDragging = false),
        "dynamic detent change always cancels settle animator",
    )
    settleAnim.finish()
    requireHybridEquals(false, settleAnim.isAnimating, "finish clears animator state")
}
