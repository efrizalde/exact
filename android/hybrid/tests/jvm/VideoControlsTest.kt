package exact.android

private fun requireTrue(cond: Boolean, msg: () -> String) {
    if (!cond) throw AssertionError(msg())
}

private fun requireEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) throw AssertionError("$label: expected <$expected>, got <$actual>")
}

private class FakeVideoTransport(
    var playing: Boolean = false,
    var muted: Boolean = true,
    var completed: Boolean = false,
    var positionMs: Int = 0,
    var durationMs: Int = 30_000,
) {
    val seekLog = ArrayList<Int>()
    var playToggleCount = 0
    var muteToggleCount = 0

    fun snapshot(): VideoControlsController.TransportSnapshot =
        VideoControlsController.TransportSnapshot(
            playing = playing,
            muted = muted,
            completed = completed,
            positionMs = positionMs,
            durationMs = durationMs,
        )

    fun togglePlayPause() {
        playToggleCount++
        if (playing) {
            playing = false
        } else {
            if (completed) {
                completed = false
                positionMs = 0
            }
            playing = true
        }
    }

    fun seekTo(targetMs: Int) {
        val clamped = if (durationMs > 0) targetMs.coerceIn(0, durationMs) else targetMs.coerceAtLeast(0)
        seekLog.add(clamped)
        positionMs = clamped
        if (durationMs > 0 && clamped < durationMs) {
            completed = false
        }
    }

    fun toggleMute() {
        muteToggleCount++
        muted = !muted
    }
}

object VideoControlsTest {
    @JvmStatic
    fun main(args: Array<String>) {
        testTimeFormattingAndScrubberMath()
        testPlayPauseAndReplayAfterCompletion()
        testScrubbingPreviewCommitAndPlayerTickIsolation()
        testMuteToggleAndTimerRefresh()
        testTapToggleAndAutoHideRules()
        testPlaybackCompletionShowsBarAndDisarmsAutoHide()
        testLifecyclePauseResumeAndDetachTeardown()
        testControlsFlagBitAndEnabledMarker()
        testInertDisabledAndPointerNoneSuppressInteractivity()
        testCanvasCompositionAndInput()
        testOffscreenRetirementPreservesAndReconcilesUserOverrides()
        testCompletedReadoutStaysPinnedAcrossSubsequentSyncs()
        testScrubbingResetsOnCancelDisableZeroDurationAndDetach()
        println("VideoControlsTest: all 13 suites passed")
    }

    private fun testTimeFormattingAndScrubberMath() {
        requireEquals("0:00", VideoControlsController.formatTime(-500), "negative time clamps to 0:00")
        requireEquals("0:00", VideoControlsController.formatTime(0), "zero time")
        requireEquals("0:05", VideoControlsController.formatTime(5_400), "single-digit seconds zero-padded")
        requireEquals("1:23", VideoControlsController.formatTime(83_000), "minute:second")
        requireEquals("1:02:03", VideoControlsController.formatTime(3_723_000), "hour:minute:second")
        requireEquals("0:05 / 0:30", VideoControlsController.formatReadout(5_000, 30_000), "known duration readout")
        requireEquals("0:05", VideoControlsController.formatReadout(5_000, 0), "unknown duration omits total")

        requireEquals(0, VideoControlsController.positionToProgress(5_000, 0), "zero duration progress is 0")
        requireEquals(0, VideoControlsController.progressToPositionMs(500, 0), "zero duration position is 0")
        requireEquals(500, VideoControlsController.positionToProgress(15_000, 30_000), "midpoint progress")
        requireEquals(15_000, VideoControlsController.progressToPositionMs(500, 30_000), "midpoint position")
        requireEquals(1000, VideoControlsController.positionToProgress(45_000, 30_000), "over-duration clamps to max")
        requireEquals(30_000, VideoControlsController.progressToPositionMs(1500, 30_000), "over-max clamps to duration")
    }

    private fun testPlayPauseAndReplayAfterCompletion() {
        val transport = FakeVideoTransport(playing = false, muted = true, completed = false, positionMs = 0, durationMs = 20_000)
        val ctrl = VideoControlsController()
        val preparing = transport.snapshot().copy(playing = null, durationMs = 0)
        ctrl.syncFromPlayer(preparing, nowMs = 500L)
        requireTrue(!ctrl.playbackAvailable) { "Play stays disabled during preparation" }
        ctrl.onTogglePlayPause(600L, transport::togglePlayPause) { preparing }
        requireEquals(0, transport.playToggleCount, "a tap before preparation cannot cancel autoplay")
        requireTrue(!ctrl.shouldPoll() && !ctrl.autoHideArmed) { "preparation does not start timers" }
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        requireTrue(ctrl.playbackAvailable) { "Play is available after preparation" }
        requireTrue(ctrl.barVisible) { "controls start visible" }
        requireTrue(!ctrl.playing) { "starts paused" }
        requireTrue(!ctrl.autoHideArmed) { "paused video must not arm auto-hide" }

        // Tap Play: starts playing and arms auto-hide.
        ctrl.onTogglePlayPause(nowMs = 2_000L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        requireEquals(1, transport.playToggleCount, "play invoked")
        requireTrue(ctrl.playing) { "controller reflects playing" }
        requireTrue(ctrl.autoHideArmed) { "playing arms auto-hide" }
        requireEquals(5_000L, ctrl.autoHideDeadlineMs, "auto-hide deadline = now + 3000ms")

        // Tap Pause: pauses playback and disarms auto-hide while keeping bar visible.
        ctrl.onTogglePlayPause(nowMs = 3_000L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        requireEquals(2, transport.playToggleCount, "pause invoked")
        requireTrue(!ctrl.playing) { "controller reflects paused" }
        requireTrue(ctrl.barVisible) { "bar stays visible when paused" }
        requireTrue(!ctrl.autoHideArmed) { "paused disarms auto-hide" }

        // Complete playback at end, then press Play to replay from 0 ms.
        transport.positionMs = 20_000
        transport.completed = true
        ctrl.onPlaybackCompleted()
        requireTrue(ctrl.completed && !ctrl.playing && ctrl.barVisible) { "completed state ready for replay" }
        ctrl.onTogglePlayPause(nowMs = 4_000L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        requireTrue(ctrl.playing && !ctrl.completed) { "replay starts playing and clears completed" }
        requireEquals(0, ctrl.positionMs, "replay seeks back to 0 ms")
        requireEquals(7_000L, ctrl.autoHideDeadlineMs, "replay arms auto-hide")
    }

    private fun testScrubbingPreviewCommitAndPlayerTickIsolation() {
        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 5_000, durationMs = 20_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        requireTrue(ctrl.autoHideArmed) { "playing video arms auto-hide" }

        ctrl.onScrubStart()
        requireTrue(ctrl.scrubbing) { "scrubbing active" }
        requireTrue(!ctrl.autoHideArmed) { "scrubbing disarms auto-hide" }
        requireTrue(!ctrl.shouldPoll()) { "scrubbing pauses player polling" }

        // Drag to 75% (15 s) while player reports stale 6 s tick: preview must NOT jump back.
        ctrl.onScrubProgress(750)
        requireEquals(15_000, ctrl.displayPositionMs(), "live scrub preview shows 15 s")
        requireEquals("0:15 / 0:20", ctrl.displayReadout(), "live scrub readout")
        transport.positionMs = 6_000
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_500L)
        requireEquals(15_000, ctrl.displayPositionMs(), "player tick must not clobber active scrub preview")

        // Release scrubber: commits seekTo(15_000), updates position, and re-arms auto-hide.
        ctrl.onScrubEnd(progress = 750, nowMs = 2_000L, seekAction = transport::seekTo, readState = transport::snapshot)
        requireTrue(!ctrl.scrubbing) { "scrubbing ended" }
        requireEquals(listOf(15_000), transport.seekLog, "seekTo called once with target ms")
        requireEquals(15_000, ctrl.positionMs, "position updated immediately to seek target")
        requireEquals(750, ctrl.displayProgress(), "progress matches seek target")
        requireTrue(ctrl.autoHideArmed) { "auto-hide re-armed after scrub while playing" }
        requireEquals(5_000L, ctrl.autoHideDeadlineMs, "auto-hide deadline refreshed after scrub")
    }

    private fun testMuteToggleAndTimerRefresh() {
        val transport = FakeVideoTransport(playing = true, muted = true, positionMs = 4_000, durationMs = 40_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        requireTrue(ctrl.muted) { "starts muted" }
        requireEquals(4_000L, ctrl.autoHideDeadlineMs, "initial auto-hide deadline")

        ctrl.onToggleMute(nowMs = 2_500L, toggleAction = transport::toggleMute, readState = transport::snapshot)
        requireEquals(1, transport.muteToggleCount, "mute toggled")
        requireTrue(!ctrl.muted) { "unmuted" }
        requireEquals(5_500L, ctrl.autoHideDeadlineMs, "mute tap refreshes auto-hide deadline")

        ctrl.onToggleMute(nowMs = 3_000L, toggleAction = transport::toggleMute, readState = transport::snapshot)
        requireTrue(ctrl.muted) { "muted again" }
        requireEquals(6_000L, ctrl.autoHideDeadlineMs, "second mute tap refreshes auto-hide deadline")
    }

    private fun testTapToggleAndAutoHideRules() {
        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 2_000, durationMs = 30_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        requireTrue(ctrl.barVisible && ctrl.autoHideArmed) { "visible and armed" }

        // Before deadline: tick does not hide.
        requireTrue(!ctrl.onTimerTick(3_999L)) { "tick before deadline keeps bar visible" }
        requireTrue(ctrl.barVisible) { "still visible before deadline" }

        // At deadline: auto-hides bar and stops polling.
        requireTrue(ctrl.onTimerTick(4_000L)) { "tick at deadline hides bar" }
        requireTrue(!ctrl.barVisible && !ctrl.autoHideArmed && !ctrl.shouldPoll()) {
            "auto-hidden bar stops polling and disarms timer"
        }

        // Tap video while hidden -> shows bar and re-arms auto-hide.
        ctrl.onTapVideo(nowMs = 5_000L)
        requireTrue(ctrl.barVisible && ctrl.autoHideArmed) { "tap reveals bar and arms auto-hide" }
        requireEquals(8_000L, ctrl.autoHideDeadlineMs, "re-armed deadline")

        // Tap empty bar background refreshes deadline without hiding.
        ctrl.onTapBar(nowMs = 6_500L)
        requireTrue(ctrl.barVisible && ctrl.autoHideArmed) { "bar tap keeps bar visible" }
        requireEquals(9_500L, ctrl.autoHideDeadlineMs, "bar tap extends deadline")

        // Tap video body while visible -> hides bar immediately.
        ctrl.onTapVideo(nowMs = 7_000L)
        requireTrue(!ctrl.barVisible && !ctrl.autoHideArmed) { "tap hides visible bar" }
    }

    private fun testPlaybackCompletionShowsBarAndDisarmsAutoHide() {
        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 10_000, durationMs = 10_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        ctrl.onTimerTick(4_000L)
        requireTrue(!ctrl.barVisible) { "bar auto-hid during playback" }

        ctrl.onPlaybackCompleted()
        requireTrue(ctrl.barVisible) { "completion reveals controls for replay" }
        requireTrue(!ctrl.playing && ctrl.completed) { "completion marks paused and completed" }
        requireTrue(!ctrl.autoHideArmed) { "completion disarms auto-hide" }
        requireEquals(10_000, ctrl.positionMs, "completion pins position to duration")
    }

    private fun testLifecyclePauseResumeAndDetachTeardown() {
        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 3_000, durationMs = 15_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        requireTrue(ctrl.autoHideArmed) { "armed before lifecycle pause" }

        ctrl.onLifecyclePause()
        requireTrue(!ctrl.autoHideArmed && !ctrl.scrubbing) { "lifecycle pause disarms timers" }

        // Resuming while playing re-arms auto-hide.
        ctrl.onLifecycleResume(transport.snapshot(), nowMs = 10_000L)
        requireTrue(ctrl.autoHideArmed) { "lifecycle resume re-arms auto-hide when playing" }
        requireEquals(13_000L, ctrl.autoHideDeadlineMs, "resume deadline")

        // Detach disables polling, timers, and further interactions cleanly.
        ctrl.detach()
        requireTrue(ctrl.detached && !ctrl.autoHideArmed && !ctrl.shouldPoll()) { "detach clears active state" }
        requireTrue(!ctrl.onTimerTick(20_000L)) { "detached controller ignores timer ticks" }
        ctrl.onTogglePlayPause(nowMs = 21_000L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        requireEquals(0, transport.playToggleCount, "detached controller ignores button actions")
    }

    private fun testControlsFlagBitAndEnabledMarker() {
        fun controls(flags: Int) = ExactVideoHost.VideoSpec(flags, 0, "clip.mp4").controls
        requireTrue(ExactVideoControls.ENABLED) { "full build compiles real ExactVideoControls with ENABLED=true" }
        requireEquals(1 shl 5, ExactVideoHost.FLAG_CONTROLS, "controls flag is bit 5")
        requireTrue(!controls(0)) { "0 has controls=false" }
        requireTrue(!controls(1 or 2 or 4 or 8 or 16)) { "bits 0..4 have controls=false" }
        requireTrue(controls(1 shl 5)) { "bit 5 sets controls=true" }
        requireTrue(controls(1 or 4 or 16 or (1 shl 5))) { "combined flags preserve bit 5" }
    }

    private fun testInertDisabledAndPointerNoneSuppressInteractivity() {
        val scene = SceneState()
        val root = SceneNode(1).apply { kind = KIND_BOX; children = intArrayOf(2) }
        val video = SceneNode(2).apply { parentId = 1; kind = KIND_VIDEO }
        scene.nodes[1] = root
        scene.nodes[2] = video
        scene.roots = intArrayOf(1)
        fun exposed() = ExactVideoControls.exposesControls(scene, video.id, ExactVideoHost.isControlsInteractive(video))
        requireTrue(exposed()) { "plain video exposes playback controls" }
        root.flags = FLAG_AX_HIDDEN
        requireTrue(!exposed() && ExactVideoHost.isControlsInteractive(video)) {
            "aria-hidden on a parent hides controls from accessibility but keeps touch"
        }
        root.flags = 0
        video.flags = FLAG_AX_HIDDEN
        requireTrue(!exposed() && ExactVideoHost.isControlsInteractive(video)) {
            "aria-hidden on a video hides controls from accessibility but keeps touch"
        }
        video.flags = 0
        requireTrue(exposed()) { "clearing aria-hidden restores the controls" }

        video.inert = true
        requireTrue(!exposed() && !ExactVideoHost.isControlsInteractive(video)) { "inert video suppresses controls" }
        video.inert = false

        video.flags = FLAG_DISABLED
        requireTrue(!ExactVideoHost.isControlsInteractive(video)) { "disabled video suppresses controls" }
        video.flags = 0

        video.textFlags = 32 // pointer-events: none
        requireTrue(!ExactVideoHost.isControlsInteractive(video)) { "pointer-events:none suppresses controls" }
        video.textFlags = 0

        // CSS pointer-events:auto on the video inside a pointer-events:none container (and disabled
        // ancestor) stays interactive because Rust resolves effective pointer-events per node.
        root.textFlags = 32
        requireTrue(ExactVideoHost.isControlsInteractive(video)) {
            "pointer-events:auto video inside pointer-events:none container must remain interactive"
        }
        root.textFlags = 0
        root.flags = FLAG_DISABLED
        requireTrue(ExactVideoHost.isControlsInteractive(video)) {
            "non-disabled video inside disabled container matches CanvasHitTest node-level check"
        }
        root.flags = 0

        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 2_000, durationMs = 20_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)
        ctrl.setInteractive(false, nowMs = 2_000L)
        requireTrue(!ctrl.interactive && !ctrl.autoHideArmed) { "non-interactive disarms auto-hide" }
        ctrl.onTapVideo(nowMs = 2_500L)
        requireTrue(ctrl.barVisible) { "tap ignored while non-interactive" }
        ctrl.onTogglePlayPause(nowMs = 2_600L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        ctrl.onToggleMute(nowMs = 2_700L, toggleAction = transport::toggleMute, readState = transport::snapshot)
        ctrl.onScrubStart()
        requireEquals(0, transport.playToggleCount, "play toggle blocked while non-interactive")
        requireEquals(0, transport.muteToggleCount, "mute toggle blocked while non-interactive")
        requireTrue(!ctrl.scrubbing) { "scrub blocked while non-interactive" }

        ctrl.setInteractive(true, nowMs = 3_000L)
        requireTrue(ctrl.interactive && ctrl.autoHideArmed) { "re-enabling interactivity restores auto-hide" }
        ctrl.onToggleMute(nowMs = 3_100L, toggleAction = transport::toggleMute, readState = transport::snapshot)
        requireEquals(1, transport.muteToggleCount, "mute works again once interactive")
    }

    private fun testCanvasCompositionAndInput() {
        val scene = SceneState()
        // Root (400x400) -> [earlierBg (10), video (2), hudWrapper (3, transparent, pointer-events:none) -> [
        //   overlayBtn (4, pointer-events:auto, rounded, over bottom-right of video),
        //   badge (5, pointer-events:none, painted, top-left of video),
        //   inertCard (6, inert, painted, top-right of video)
        // ]]
        val root = SceneNode(1).apply {
            kind = KIND_BOX; width = 400f; height = 400f
            children = intArrayOf(10, 2, 3)
        }
        val earlierBg = SceneNode(10).apply {
            parentId = 1; kind = KIND_BUTTON; x = 20f; y = 100f; width = 300f; height = 200f
            flags = FLAG_PRESSABLE; bgColor = 0xFF333333.toInt(); text = "Behind"
        }
        val video = SceneNode(2).apply {
            parentId = 1; kind = KIND_VIDEO; x = 20f; y = 100f; width = 300f; height = 200f
        }
        val hudWrapper = SceneNode(3).apply {
            parentId = 1; kind = KIND_BOX; x = 20f; y = 100f; width = 300f; height = 200f
            bgColor = 0; textFlags = 32 // transparent + pointer-events: none
            children = intArrayOf(4, 5, 6)
        }
        val overlayBtn = SceneNode(4).apply {
            parentId = 3; kind = KIND_BUTTON; x = 200f; y = 150f; width = 90f; height = 40f
            flags = FLAG_PRESSABLE; bgColor = 0xFF1E88E5.toInt(); text = "Action"
            radiusTL = 8f; radiusTR = 8f; radiusBR = 8f; radiusBL = 8f
        }
        val badge = SceneNode(5).apply {
            parentId = 3; kind = KIND_BOX; x = 10f; y = 10f; width = 60f; height = 24f
            bgColor = 0xCC000000.toInt(); textFlags = 32 // pointer-events: none
        }
        val inertCard = SceneNode(6).apply {
            parentId = 3; kind = KIND_BOX; x = 220f; y = 10f; width = 60f; height = 24f
            bgColor = 0xFF444444.toInt(); inert = true
        }
        for (n in listOf(root, earlierBg, video, hudWrapper, overlayBtn, badge, inertCard)) {
            scene.nodes[n.id] = n
        }
        scene.roots = intArrayOf(1)

        val touch = object : VideoTouch {
            override fun hitsBar(fromBottomDp: Float) = fromBottomDp < 44f
            override fun tap() = Unit
        }
        scene.videoControls = { id -> touch.takeIf { id == video.id } }
        fun hit(x: Float, y: Float) = hitTestScene(scene, 0, { null }, x, y)
        requireEquals(4, hit(260f, 270f).pressableId, "later button takes the tap")
        requireEquals(2, hit(140f, 270f).nativeViewId, "uncovered bar takes the tap")
        val bodyHit = hit(140f, 200f)
        requireEquals(touch, bodyHit.videoTap, "video body toggles the bar")
        fun canTap() = shouldFirePressOnUp(
            false, bodyHit.pressableId, bodyHit.pressableGen, scene, 140f, 200f, 140f, 200f, 2f, bodyHit.videoTap,
        )
        requireTrue(canTap()) { "body tap without an authored press handler" }
        video.generation++
        requireTrue(!canTap()) { "a replacement video must ignore the old contact" }
        video.generation--
        val replacement = object : VideoTouch by touch {}
        scene.videoControls = { replacement }
        requireTrue(!canTap()) { "a new source must ignore the old contact" }
        scene.videoControls = { id -> touch.takeIf { id == video.id } }
        requireEquals(touch, hit(50f, 120f).videoTap, "pointer-events none preserves taps")
        requireEquals(touch, hit(250f, 120f).videoTap, "inert badge preserves taps")

        // A border on a transparent wrapper must leave the controls visible through its center.
        hudWrapper.borderTop = 1f
        hudWrapper.borderColorTop = 0xff000000.toInt()
        val z = ExactVideoHost.computeVideoStackZ(listOf(10, 2))
        val videoZ = z.getValue(2)
        val controlsZ = ExactVideoControls.stackZ(videoZ)
        requireTrue(videoZ < controlsZ && controlsZ < 0f) { "bar between video and canvas" }
        requireTrue(ExactVideoControls.stackZ(z.getValue(10)) < videoZ) { "later video covers earlier bar" }
        requireEquals(2, hit(44f, 278f).nativeViewId, "Play under a transparent wrapper with a top border")
        video.flags = FLAG_DISABLED
        requireEquals(0, hit(44f, 278f).nativeViewId, "disabled video")
        video.flags = 0
        video.radiusBL = 40f
        requireEquals(0, hit(21f, 299f).nativeViewId, "outside a rounded video corner")
        scene.videoControls = null
        requireTrue(!canTap()) { "removing the controls cancels a body tap" }
        requireEquals(0, hit(44f, 278f).nativeViewId, "unmounted controls")

        // Scrolled video passing behind a fixed-position later sibling button tracks scroll offset.
        val scrollScene = SceneState()
        val sRoot = SceneNode(1).apply { kind = KIND_BOX; width = 400f; height = 600f; children = intArrayOf(2, 4) }
        val scroller = SceneNode(2).apply {
            parentId = 1; kind = KIND_SCROLL; width = 400f; height = 400f
            flags = FLAG_SCROLLS; scrollY = 50f; contentHeight = 900f; children = intArrayOf(3)
        }
        val sVideo = SceneNode(3).apply {
            parentId = 2; kind = KIND_VIDEO; x = 0f; y = 100f; width = 300f; height = 200f
        }
        val fixedFab = SceneNode(4).apply {
            parentId = 1; kind = KIND_BUTTON; x = 220f; y = 200f; width = 60f; height = 40f
            flags = FLAG_PRESSABLE; bgColor = 0xFFFF5722.toInt(); text = "FAB"
        }
        for (n in listOf(sRoot, scroller, sVideo, fixedFab)) scrollScene.nodes[n.id] = n
        scrollScene.roots = intArrayOf(1)
        scrollScene.videoControls = { id -> touch.takeIf { id == sVideo.id } }
        fun scrolledHit(x: Float, y: Float) = hitTestScene(scrollScene, 0, { null }, x, y)
        requireEquals(4, scrolledHit(240f, 220f).pressableId, "fixed button over scrolled bar")
        requireEquals(3, scrolledHit(40f, 220f).nativeViewId, "scrolled bar")
        val body = scrolledHit(40f, 150f)
        requireEquals(touch, body.videoTap, "scrolled video")
        requireEquals(2, body.scrollId, "video drag starts on canvas with its scroller")
        requireEquals(null, scrolledHit(40f, 260f).videoTap, "outside scrolled video")
    }

    private fun testOffscreenRetirementPreservesAndReconcilesUserOverrides() {
        val store = ExactVideoHost.VideoPositionStore()
        // Auto-playing muted video where user paused and unmuted via controls before scrolling offscreen.
        store.save(
            nodeId = 7,
            generation = 2,
            src = "clip.mp4",
            bundled = true,
            positionMs = 12_500,
            completed = false,
            controls = true,
            userPausedOverride = true,
            userMutedOverride = false,
            authoredPaused = false,
            authoredMuted = true,
        )

        // Same authored props while offscreen keep both overrides and position intact.
        store.reconcileSpec(
            nodeId = 7,
            src = "clip.mp4",
            bundled = true,
            controls = true,
            authoredPaused = false,
            authoredMuted = true,
        )
        val peeked = store.peek(7, 2, "clip.mp4", bundled = true)!!
        requireEquals(12_500, peeked.positionMs, "position preserved on peek")
        requireEquals(true, peeked.userPausedOverride, "user pause override preserved across offscreen retire")
        requireEquals(false, peeked.userMutedOverride, "user unmute override preserved across offscreen retire")

        // Restoring into onPrepared keeps video paused at saved position instead of auto-resuming.
        val plan = ExactVideoHost.planPreparedPlayback(
            paused = peeked.userPausedOverride ?: false,
            loop = false,
            savedPositionMs = peeked.positionMs,
            savedCompleted = peeked.completed,
            durationMs = 30_000,
        )
        requireEquals(false, plan.shouldStart, "restored user pause override must not auto-start")
        requireEquals(12_500, plan.seekToMs, "restored seek keeps saved position")

        // Changing authored paused while offscreen clears ONLY pause override, preserving unmute override.
        store.reconcileSpec(
            nodeId = 7,
            src = "clip.mp4",
            bundled = true,
            controls = true,
            authoredPaused = true,
            authoredMuted = true,
        )
        val afterAuthoredPause = store.peek(7, 2, "clip.mp4", bundled = true)!!
        requireEquals(null, afterAuthoredPause.userPausedOverride, "authored paused change clears pause override")
        requireEquals(false, afterAuthoredPause.userMutedOverride, "unchanged authored muted keeps unmute override")

        // Changing authored muted while offscreen clears mute override.
        store.reconcileSpec(
            nodeId = 7,
            src = "clip.mp4",
            bundled = true,
            controls = true,
            authoredPaused = true,
            authoredMuted = false,
        )
        requireEquals(null, store.peek(7, 2, "clip.mp4", bundled = true)!!.userMutedOverride, "authored muted change clears mute override")

        // Turning controls=false while offscreen clears both overrides while preserving playback position.
        store.save(
            nodeId = 7,
            generation = 2,
            src = "clip.mp4",
            bundled = true,
            positionMs = 15_000,
            completed = false,
            controls = true,
            userPausedOverride = true,
            userMutedOverride = false,
            authoredPaused = false,
            authoredMuted = true,
        )
        store.reconcileSpec(
            nodeId = 7,
            src = "clip.mp4",
            bundled = true,
            controls = false,
            authoredPaused = false,
            authoredMuted = true,
        )
        val afterControlsOff = store.consume(7, 2, "clip.mp4", bundled = true)!!
        requireEquals(15_000, afterControlsOff.positionMs, "controls=false keeps playback position")
        requireEquals(null, afterControlsOff.userPausedOverride, "controls=false clears pause override")
        requireEquals(null, afterControlsOff.userMutedOverride, "controls=false clears mute override")

        // A single update hides the view and changes playback. The binding is
        // retired before it sees the new flags. The next update brings it back.
        fun retire(flags: Int): ExactVideoHost.SavedPlaybackPosition {
            val current = ExactVideoHost.VideoSpec(flags or 16, 0, "clip.mp4")
            store.save(
                7, 2, current.src, true, 12_500, false, controls = true,
                userPausedOverride = true, userMutedOverride = false,
                authoredPaused = false, authoredMuted = true, current = current,
            )
            store.reconcileSpec(7, current.src, true, controls = true, authoredPaused = false, authoredMuted = true)
            return store.consume(7, 2, current.src, true)!!
        }
        val hidden = retire(4)
        requireEquals(12_500, hidden.positionMs, "hiding controls on retirement keeps position")
        requireEquals(null, hidden.userMutedOverride, "retired controls must not restore an unmute")
        requireEquals(null, hidden.userPausedOverride, "retired controls must not restore a pause")
        val paused = retire(ExactVideoHost.FLAG_CONTROLS or 1 or 4)
        requireEquals(false, paused.userMutedOverride, "changing only pause keeps user volume")
        requireEquals(null, paused.userPausedOverride, "changing pause on retirement clears user pause")
        val unmuted = retire(ExactVideoHost.FLAG_CONTROLS)
        requireEquals(true, unmuted.userPausedOverride, "changing only mute keeps user pause")
        requireEquals(null, unmuted.userMutedOverride, "changing mute on retirement clears user volume")

        // Changing src while offscreen removes the saved entry completely.
        store.save(7, 2, "clip.mp4", true, 5_000, false, controls = true, userPausedOverride = true, authoredPaused = false)
        store.reconcileSpec(7, "other.mp4", true, controls = true, authoredPaused = false, authoredMuted = false)
        requireEquals(null, store.peek(7, 2, "clip.mp4", bundled = true), "src change drops saved state")
    }

    private fun testCompletedReadoutStaysPinnedAcrossSubsequentSyncs() {
        val transport = FakeVideoTransport(playing = false, muted = true, completed = true, positionMs = 0, durationMs = 40_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(
            VideoControlsController.TransportSnapshot(playing = true, muted = true, completed = false, positionMs = 39_500, durationMs = 40_000),
            nowMs = 1_000L,
        )
        ctrl.onPlaybackCompleted()
        requireEquals("0:40 / 0:40", ctrl.displayReadout(), "completion pins readout to duration")
        requireEquals(1000, ctrl.displayProgress(), "completion pins scrubber to max")

        // Subsequent app update syncs while MediaPlayer reports currentPosition == 0 after completion.
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 2_000L)
        requireEquals(40_000, ctrl.displayPositionMs(), "syncFromPlayer keeps completed position pinned at duration")
        requireEquals(1000, ctrl.displayProgress(), "syncFromPlayer keeps scrubber pinned at max")
        requireEquals("0:40 / 0:40", ctrl.displayReadout(), "syncFromPlayer must not flip readout to 0:00")

        // Toggling mute while completed also keeps completed position pinned.
        ctrl.onToggleMute(nowMs = 3_000L, toggleAction = transport::toggleMute, readState = transport::snapshot)
        requireTrue(!ctrl.muted) { "mute toggled while completed" }
        requireEquals("0:40 / 0:40", ctrl.displayReadout(), "mute toggle while completed keeps readout pinned")

        // Replaying clears completed and returns position to 0:00.
        ctrl.onTogglePlayPause(nowMs = 4_000L, toggleAction = transport::togglePlayPause, readState = transport::snapshot)
        requireTrue(ctrl.playing && !ctrl.completed) { "replay clears completed" }
        requireEquals("0:00 / 0:40", ctrl.displayReadout(), "replay resets readout to 0:00")
    }

    private fun testScrubbingResetsOnCancelDisableZeroDurationAndDetach() {
        val transport = FakeVideoTransport(playing = true, muted = false, positionMs = 5_000, durationMs = 20_000)
        val ctrl = VideoControlsController()
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 1_000L)

        // 1. ACTION_CANCEL during scrub clears scrubbing and re-arms auto-hide; stale end does not seek.
        ctrl.onScrubStart()
        ctrl.onScrubProgress(600)
        requireTrue(ctrl.scrubbing) { "scrub started" }
        ctrl.onScrubCancel(nowMs = 2_000L)
        requireTrue(!ctrl.scrubbing) { "onScrubCancel clears scrubbing" }
        requireTrue(ctrl.autoHideArmed) { "onScrubCancel re-arms auto-hide when playing" }
        ctrl.onScrubEnd(600, nowMs = 2_100L, seekAction = transport::seekTo, readState = transport::snapshot)
        requireEquals(0, transport.seekLog.size, "stale onScrubEnd after cancel must not seek")

        // 2. Duration becoming 0 (src change / player release) clears scrubbing and blocks stale end.
        ctrl.onScrubStart()
        requireTrue(ctrl.scrubbing) { "scrub restarted" }
        ctrl.syncFromPlayer(
            VideoControlsController.TransportSnapshot(playing = false, muted = false, completed = false, positionMs = 0, durationMs = 0),
            nowMs = 3_000L,
        )
        requireTrue(!ctrl.scrubbing) { "zero duration clears scrubbing" }
        ctrl.onScrubEnd(500, nowMs = 3_100L, seekAction = transport::seekTo, readState = transport::snapshot)
        requireEquals(0, transport.seekLog.size, "stale onScrubEnd after zero duration must not seek")

        // 3. setInteractive(false) and detach() clear scrubbing.
        ctrl.syncFromPlayer(transport.snapshot(), nowMs = 4_000L)
        ctrl.onScrubStart()
        requireTrue(ctrl.scrubbing) { "scrub active before non-interactive" }
        ctrl.setInteractive(false, nowMs = 4_100L)
        requireTrue(!ctrl.scrubbing) { "setInteractive(false) clears scrubbing" }

        ctrl.setInteractive(true, nowMs = 4_200L)
        ctrl.onScrubStart()
        requireTrue(ctrl.scrubbing) { "scrub active before detach" }
        ctrl.detach()
        requireTrue(!ctrl.scrubbing) { "detach clears scrubbing" }
    }
}
