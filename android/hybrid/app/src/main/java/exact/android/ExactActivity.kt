package exact.android

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.TypedValue
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.FrameLayout
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import exact.android.images.ImageStore
import exact.android.power.*
import java.io.FileDescriptor
import java.io.PrintWriter
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

internal fun presentationHandler(looper: Looper): Handler = Handler.createAsync(looper)

/**
 * Android Activity hosting the hybrid HWUI canvas and native platform primitives (LLP 1207 Q2).
 * All native library loading, plan decoding, layout, and network work run off the UI thread (P2).
 */
class ExactActivity : WakeActivity() {
    // One FIFO for every owner result. A pending traversal can still draw a ready scene.
    private val presentations = presentationHandler(Looper.getMainLooper())

    private val results = OwnerResults { presentations.post(it) }
    private var framePending = false
    private val presentInput = Runnable {
        framePending = false
        if (!activityDestroyed) results.beforeDraw()
    }

    private fun checkInputFrame() {
        if (framePending || activityDestroyed || !::canvasView.isInitialized) return
        framePending = true
        canvasView.postOnAnimation(presentInput)
    }

    internal fun postOwnerResult(action: Runnable) {
        results.post(action)
    }

    private enum class DrainOutcome {
        IDLE,
        WITHHELD,
        DELTA,
    }

    private data class DeferredUiCallback(
        val targetSeq: Long,
        val action: () -> Unit,
    )

    private class OwnerSettleWaiter(
        var targetAckSeq: Long,
        var followUpAllowed: Boolean,
        val action: () -> Unit,
    )

    private val owner = OwnerGate("ExactOwner")
    private val deadlineWake = DeadlineWake(owner, { sessionHandle }, { nowMs() }) { drainOwner() }
    private val deferredUiCallbacks = ArrayDeque<DeferredUiCallback>(8)
    private var ownerSettleWaiters: ArrayList<OwnerSettleWaiter>? = null
    private var lastIssuedFlightSeq: Long = 0L
    private var consecutiveDecodeFailures: Int = 0
    @Volatile private var activityDestroyed: Boolean = false
    private lateinit var httpTransport: HttpTransport
    private lateinit var httpCoordinator: OwnerHttpCoordinator
    private lateinit var keptStore: ExactKeptStore
    private lateinit var preloadCache: ExactPreloadCache
    private val quietScratch = FloatArray(2)
    private val readyImageUrls = ArrayList<String>(32)

    private lateinit var rootLayout: FrameLayout
    private lateinit var canvasView: ExactCanvasView
    private lateinit var fieldHost: ExactFieldHost
    private lateinit var videoHost: ExactVideoHost
    private val localCalls: LocalCallSlot? = if (EXACT_LOCAL_CALLS) localCallHost(this) else null
    private var nativeViewHost: NativeViewHostSlot? = null
    private lateinit var dialogHost: ExactDialogHost
    private lateinit var measurer: TextMeasurer
    private lateinit var fonts: ExactFontRegistry
    private lateinit var images: ImageStore
    private val scene = SceneState()
    private val externalLink = ExactExternalLink()

    @Volatile private var sessionHandle: Long = 0L
    @Volatile private var appHandle: Long = 0L
    @Volatile private var scrollWakeCount: Int = 0
    private var windowSessionId: Long = 0L
    private var isPrimaryWindow: Boolean = true
    private var isRootedWindow: Boolean = false
    @Volatile private var foldBridge: ExactFoldBridge? = null
    private val worldHost = ExactWorldHost()
    private val worldPostQueue = ExactWorldPostQueue()
    private var backCallback: OnBackInvokedCallback? = null
    private var backCallbackRegistered: Boolean = false
    private var backCallbackGen: Int = 0
    private var activityPaused: Boolean = false
    private var bootStartMs: Long = 0L
    private var windowBgCleared: Boolean = false
    private var reportedFullyDrawn: Boolean = false
    private var insetTopDp: Float = 0f
    private var insetRightDp: Float = 0f
    private var insetBottomDp: Float = 0f
    private var insetLeftDp: Float = 0f
    private var keyboardDp = 0f
    internal data class WindowSample(
        val width: Float, val height: Float, val font: Float, val top: Float, val right: Float,
        val bottom: Float, val left: Float, val keyboard: Float,
    )
    private lateinit var lastWindow: WindowSample
    private var darkMode = false
    private var activityResumed = false
    private val clipboard = if (ExactClipboardWriter.selected) {
        ExactClipboardWriter(this, owner, { sessionHandle }, { appHandle })
    } else null

    private val themeState = ExactThemeState()

    private val flushImagesRunnable = Runnable {
        readyImageUrls.clear()
        images.drainReadyUrls(readyImageUrls)
        var anyDirty = false
        for (i in 0 until readyImageUrls.size) {
            val ids = scene.imageNodesByUrl[readyImageUrls[i]] ?: continue
            for (id in ids) {
                scene.nodes[id]?.let { n ->
                    n.cachedShader = null
                    n.cachedShaderBmp = null
                }
                scene.markEnclosingRowDirty(id)
                anyDirty = true
            }
        }
        if (anyDirty) {
            canvasView.invalidate()
            if (::dialogHost.isInitialized) dialogHost.invalidateCanvases()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (EXACT_LOCAL_CALLS) localCalls?.restoreRequests(savedInstanceState)
        bootStartMs = SystemClock.uptimeMillis()

        darkMode = isNightMode(resources.configuration)
        themeState.initFrom(this)
        scene.tier2.seedConfig(
            resources.configuration.fontScale,
            resources.configuration.locales.toLanguageTags(),
        )
        applyEdgeToEdge(darkMode)

        val dm = resources.displayMetrics
        val density = dm.density
        fonts = ExactFontRegistry(assets)
        scene.tier2.attachFonts(fonts)
        measurer = PlanTextMeasurer(density, fonts, scene.tier2.createShaper())

        // Read initial window bounds and system bar insets immediately so native boot,
        // LaunchSet HTTP preloads, and initial layout overlap with Android window creation.
        val initW: Float
        val initH: Float
        if (Build.VERSION.SDK_INT >= 30) {
            val metrics = windowManager.currentWindowMetrics
            val bounds = metrics.bounds
            val safe = metrics.windowInsets.getInsetsIgnoringVisibility(SAFE_AREA_INSET_TYPES)
            initW = bounds.width() / density
            initH = bounds.height() / density
            insetTopDp = safe.top / density
            insetRightDp = safe.right / density
            insetBottomDp = safe.bottom / density
            insetLeftDp = safe.left / density
        } else {
            initW = dm.widthPixels / density
            initH = dm.heightPixels / density
        }
        val initialWindow = sampleWindow(initW, initH)
        lastWindow = initialWindow
        val bootDark = darkMode
        val appHost = application as? ExactAppHost
        val launchSpec = resolveLaunchIntent(intent, savedInstanceState, appHost)
        isPrimaryWindow = launchSpec.isPrimary
        isRootedWindow = launchSpec.isRooted
        val initialUrl = launchSpec.initialUrl
        val savedNav = savedInstanceState?.getByteArray("exact_nav")
        if (appHost != null) {
            windowSessionId = appHost.nextSessionId()
            appHost.registerActivity(windowSessionId, this)
        }
        val primaryArg = isPrimaryWindow
        val rootedArg = isRootedWindow
        val sidArg = windowSessionId
        val waker = object : AuthFenceWaker {
            override fun onAuthFenceWake() {
                owner.execute {
                    val h = sessionHandle
                    if (h != 0L && Native.syncAuthFence(h)) {
                        drainOwner()
                    }
                }
            }
        }

        httpTransport = if (appHost != null) {
            HttpTransport({ appHost.sharedHttpBackend() ?: HttpTransport.createBackend(this) }, ownsBackend = false)
        } else {
            HttpTransport({ HttpTransport.createBackend(this) }, ownsBackend = true)
        }
        httpCoordinator = OwnerHttpCoordinator(
            transport = httpTransport,
            logWarn = { msg -> android.util.Log.w("Exact", msg) },
            onComplete = { id, reply ->
                val h = sessionHandle
                val body = reply.body
                if (h == 0L || body == null) {
                    false
                } else {
                    Native.completeHttp(h, id, reply.status, HttpTransport.encodeHeadersFrame(reply.headers), body, nowMs())
                }
            },
            onFail = { id, kind, msg ->
                val h = sessionHandle
                if (h != 0L) {
                    Native.failHttp(h, id, kind, msg, nowMs())
                }
            },
        )

        keptStore = ExactKeptStore(cacheDir)
        preloadCache = ExactPreloadCache(assets::open)

        // Fire route-independent, guard-safe launch requests from baked `assets/launch.exls`
        // BEFORE `Native.ensureLoaded()` runs `System.loadLibrary` (`LLP 1240.002` D3).
        // Decode & dispatch on a background worker so `onCreate()` never blocks UI display on
        // asset I/O or `HttpEngine` initialization.
        val exlsFuture = preloadCache.startExlsPreload(httpTransport, keptStore::execute)

        owner.post {
            if (owner.isClosed()) return@post
            Native.ensureLoaded()
            val plan = assets.open("app.plan").use { it.readBytes() }
            val exlsManifest = try { exlsFuture.get() } catch (_: Throwable) { null }
            if (owner.isClosed()) return@post
            preloadCache.enqueueLaunchRequests(plan, initialUrl, exlsManifest, httpTransport)
            val sharedApp = appHost?.sharedAppHandle(plan) ?: 0L
            appHandle = sharedApp
            val keptBytes = if (primaryArg && !rootedArg) keptStore.read() else null
            val h = ExactIbexBoot.createSessionHandle(
                assets, sharedApp, sidArg, primaryArg, rootedArg, initialUrl, savedNav,
                plan, keptBytes, initialWindow, measurer, waker,
            )
            if (h != 0L) {
                if (owner.isClosed()) {
                    Native.destroy(h)
                    return@post
                }
                sized = initialWindow
                // Before the first revision is taken: a plan without cover is laid out in the safe area.
                syncViewportFit(h)
                if (bootDark) {
                    Native.setDark(h, true)
                }
                themeState.applyToSession(h)
                val initialWorld = worldHost.latestRecord()
                if (initialWorld != null) {
                    try {
                        Native.setSurfaceRecord(h, "world", initialWorld)
                    } catch (_: UnsatisfiedLinkError) {
                    }
                }
                val initialFold = foldBridge?.latestGeometry
                if (initialFold != null && initialFold.dualScreen) {
                    try {
                        Native.setFoldGeometry(
                            h,
                            true,
                            initialFold.horizontal,
                            initialFold.hingeXDp,
                            initialFold.hingeWDp,
                            initialFold.hingeYDp,
                            initialFold.hingeHDp,
                        )
                    } catch (_: UnsatisfiedLinkError) {
                    }
                }
                sessionHandle = h
                drainOwner()
            }
            preloadCache.finishLaunch()
        }

        images = ImageStore(this, assets, httpTransport, preloadCache::rewriteOrigin) {
            canvasView.postOnAnimation(flushImagesRunnable)
        }
        val vectors = ExactVectorRenderer(assets).also { it.attach(scene) }

        rootLayout = FrameLayout(this)
        canvasView = ExactCanvasView(
            context = this,
            scene = scene,
            measurer = measurer,
            images = images, vectors = vectors, themeState = themeState,
            onPress = ::dispatchPressOnOwner,
            onScrollReport = { nodeId, offset -> dispatchScrollReportOnOwner(canvasView, nodeId, offset) },
            onGestureCommit = { rev, node, gen, wireKind, payload ->
                dispatchGestureCommitOnOwner(canvasView, rev, node, gen, wireKind, payload)
            },
            onLocalScroll = {
                syncNativeFields()
                syncSceneImages()
                if (::videoHost.isInitialized) videoHost.sync()
                if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost?.syncNativeViewHost()
            },
        )
        scene.layoutMotion.onFrame {
            canvasView.layoutFrame()
            if (::dialogHost.isInitialized) dialogHost.layoutFrame()
        }
        canvasView.isDarkMode = darkMode
        canvasView.isAnnouncementSurfaceActive = {
            activityResumed && (!::dialogHost.isInitialized || !dialogHost.hasOpenDialog())
        }
        fieldHost = createFieldHost(rootLayout, canvasView, canvasView.isAnnouncementSurfaceActive)
        if (ExactPredictiveBack.ENABLED) {
            canvasView.onPredictiveBackTransformChanged = { frame, outId, outX, outY ->
                fieldHost.applyPredictiveBackTransform(frame, outId, outX, outY)
            }
        }
        worldHost.attach(
            this,
            rootLayout,
            canvasView,
            onRecord = { target, json ->
                owner.execute {
                    val h = sessionHandle
                    if (h != 0L) {
                        var changed = false
                        try {
                            changed = Native.setSurfaceRecord(h, target, json)
                        } catch (_: UnsatisfiedLinkError) {
                        }
                        if (changed || worldPostQueue.isNotEmpty()) {
                            drainOwner()
                        }
                    }
                }
            },
            onWake = {
                owner.execute {
                    if (sessionHandle != 0L && worldPostQueue.isNotEmpty()) {
                        drainOwner()
                    }
                }
            },
        )
        rootLayout.addView(
            canvasView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )
        videoHost = ExactVideoHost(this, rootLayout, scene, canvasView, preloadCache::rewriteOrigin)
        scene.videoTailHook = { buf -> videoHost.applyTail(buf) }
        scene.videoClearHook = { hardReset -> if (hardReset) videoHost.resetAll() else videoHost.clear() }
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            nativeViewHost = createNativeViewHostSlot(
                context = this,
                packageName = packageName,
                rootLayout = rootLayout,
                scene = scene,
                canvasView = canvasView,
                onNativeEvent = { rev, node, gen, wireKind, payload ->
                    dispatchGestureCommitOnOwner(canvasView, rev, node, gen, wireKind, payload)
                },
                onHardResetSheets = { if (::dialogHost.isInitialized) dialogHost.resetNativeViews() },
            )
            nativeViewHost?.observeNativeUpdates(
                retry = { targets -> owner.post { localCalls?.refreshTargets(targets) } },
                measure = { report -> owner.post { if (report(sessionHandle)) drainOwner() } },
            )
        }
        dialogHost = ExactDialogHost(
            activity = this,
            scene = scene,
            measurer = measurer,
            images = images,
            vectors = vectors,
            themeState = themeState,
            owner = owner,
            handleProvider = { sessionHandle },
            nowMsProvider = ::nowMs,
            onDrainOwner = { drainOwner() },
            onPress = ::dispatchPressOnOwner,
            onScrollReport = ::dispatchScrollReportOnOwner,
            onGestureCommit = ::dispatchGestureCommitOnOwner,
            onCreateSheetFieldHost = ::createFieldHost,
            onCreateSheetNativeViewHost = if (EXACT_NATIVE_VIEWS_ENABLED) {
                nativeViewHost?.let { host ->
                    { card, cv -> host.createSheetNativeViewHostSlot(card, cv) }
                }
            } else {
                null
            },
            onSheetLocalScroll = { syncSceneImages() },
            onCaptureHostFieldFocus = { if (::fieldHost.isInitialized) fieldHost.focusedField() else null },
            onCaptureHostAxFocus = { canvasView.focusedAccessibilityTarget() },
            onRestoreHostFocus = { savedField, savedAx ->
                if (!activityDestroyed) {
                    if (::fieldHost.isInitialized) {
                        fieldHost.restoreDeferredFocus()
                        if (savedField != null) fieldHost.restoreFocusIfLive(savedField)
                    }
                    if (savedAx != 0L) canvasView.restoreAccessibilityTarget(savedAx)
                }
            },
            onDrainOwnerAndSettle = if (ExactPredictiveBack.ENABLED || ExactDialogHost.ENABLED) {
                ::drainOwnerAndNotifyUi
            } else {
                null
            },
            onSurfaceActivityChanged = {
                if (::canvasView.isInitialized) {
                    canvasView.onSurfaceActivityChanged(canvasView.isAnnouncementSurfaceActive())
                }
            },
        )
        scene.dialogTailHook = { buf -> dialogHost.applyTail(buf) }
        scene.dialogClearHook = { dialogHost.clear() }
        if (videoHost.enabled) {
            canvasView.videoAncestorCheck = { id -> videoHost.isVideoAncestor(id) }
            canvasView.videoPreLayerPunch = videoHost::punchVideoDescendants
            if (EXACT_NATIVE_VIEWS_ENABLED) {
                canvasView.videoVisibleCheck = videoHost::isVideoVisible
                canvasView.videoLiveSpecCheck = videoHost::hasLiveVideoSpec
                canvasView.videoSpecAncestorCheck = videoHost::isAnyVideoSpecAncestor
                canvasView.setVideoTransformListener { videoHost.sync() }
            }
        }
        setContentView(rootLayout)
        canvasView.requestFocus()

        foldBridge = ExactFoldBridge(this) { geom ->
            owner.execute {
                val h = sessionHandle
                if (h != 0L) {
                    try {
                        Native.setFoldGeometry(
                            h,
                            geom.dualScreen,
                            geom.horizontal,
                            geom.hingeXDp,
                            geom.hingeWDp,
                            geom.hingeYDp,
                            geom.hingeHDp,
                        )
                        drainOwner()
                    } catch (_: UnsatisfiedLinkError) {
                    }
                }
            }
        }.also { it.start() }

        rootLayout.setOnApplyWindowInsetsListener { v, insets ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val safe = insets.getInsets(SAFE_AREA_INSET_TYPES)
                keyboardDp = insets.getInsets(WindowInsets.Type.ime()).bottom / density
                insetTopDp = safe.top / density
                insetRightDp = safe.right / density
                insetBottomDp = safe.bottom / density
                insetLeftDp = safe.left / density
            } else {
                // API 29: union system window insets (bars + IME) with display cutout safe insets.
                @Suppress("DEPRECATION")
                val sysT = insets.systemWindowInsetTop
                @Suppress("DEPRECATION")
                val sysR = insets.systemWindowInsetRight
                @Suppress("DEPRECATION")
                val sysB = insets.systemWindowInsetBottom
                @Suppress("DEPRECATION")
                val sysL = insets.systemWindowInsetLeft
                val cutout = insets.displayCutout
                insetTopDp = unionInsetPx(sysT, cutout?.safeInsetTop ?: 0) / density
                insetRightDp = unionInsetPx(sysR, cutout?.safeInsetRight ?: 0) / density
                insetBottomDp = unionInsetPx(sysB, cutout?.safeInsetBottom ?: 0) / density
                insetLeftDp = unionInsetPx(sysL, cutout?.safeInsetLeft ?: 0) / density
            }
            if (v.width > 0 && v.height > 0) {
                maybeResize(v.width / density, v.height / density)
            }
            insets
        }

        rootLayout.addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ ->
            if (v.width > 0 && v.height > 0) {
                maybeResize(v.width / density, v.height / density)
            }
        }
        applySystemBarAppearance(darkMode)
    }

    private fun createFieldHost(
        container: FrameLayout,
        targetCanvas: ExactCanvasView?,
        isSurfaceActive: () -> Boolean,
    ): ExactFieldHost =
        ExactFieldHost(
            context = this,
            packageName = packageName,
            rootLayout = container,
            scene = scene,
            canvasView = targetCanvas,
            isSurfaceActive = isSurfaceActive,
            fonts = fonts,
            onDispatchText = { nodeId, rev, gen, value, secure, onSettled ->
                checkInputFrame()
                owner.post {
                    val h = sessionHandle
                    var accepted = false
                    var queued = false
                    var outcome = DrainOutcome.IDLE
                    var waitSeq = 0L
                    if (h != 0L) {
                        accepted = Native.text(h, rev, nodeId, gen, value, secure, nowMs())
                        outcome = drainOwner()
                        if (outcome == DrainOutcome.WITHHELD) {
                            waitSeq = Native.inFlightSeq(h) + 1L
                        }
                        queued = try {
                            Native.fieldEditQueued(h, rev, nodeId, gen)
                        } catch (_: UnsatisfiedLinkError) {
                            false
                        }
                    }
                    postOwnerResult {
                        if (activityDestroyed) return@postOwnerResult
                        if (outcome == DrainOutcome.WITHHELD && waitSeq > 0L) {
                            deferredUiCallbacks.addLast(
                                DeferredUiCallback(waitSeq) { onSettled(gen, accepted, queued) },
                            )
                        } else {
                            onSettled(gen, accepted, queued)
                        }
                    }
                }
            },
            onDispatchSubmit = { nodeId, rev, gen, flushText, secure, onSettled ->
                owner.post {
                    val h = sessionHandle
                    var accepted = false
                    var queued = false
                    var outcome = DrainOutcome.IDLE
                    var waitSeq = 0L
                    if (h != 0L) {
                        val flushOk = if (flushText != null) {
                            Native.text(h, rev, nodeId, gen, flushText, secure, nowMs())
                        } else {
                            true
                        }
                        if (flushOk) {
                            accepted = try {
                                Native.submit(h, rev, nodeId, gen, nowMs())
                            } catch (_: UnsatisfiedLinkError) {
                                false
                            }
                        }
                        outcome = drainOwner()
                        if (outcome == DrainOutcome.WITHHELD) {
                            waitSeq = Native.inFlightSeq(h) + 1L
                        }
                        queued = try {
                            Native.fieldEditQueued(h, rev, nodeId, gen)
                        } catch (_: UnsatisfiedLinkError) {
                            false
                        }
                    }
                    postOwnerResult {
                        if (activityDestroyed) return@postOwnerResult
                        if (outcome == DrainOutcome.WITHHELD && waitSeq > 0L) {
                            deferredUiCallbacks.addLast(
                                DeferredUiCallback(waitSeq) { onSettled(gen, accepted, queued) },
                            )
                        } else {
                            onSettled(gen, accepted, queued)
                        }
                    }
                }
            },
            onDispatchFocus = { nodeId, rev, gen, hasFocus ->
                val wireKind = if (hasFocus) NATIVE_EVENT_FOCUS else NATIVE_EVENT_BLUR
                owner.execute {
                    val h = sessionHandle
                    if (h != 0L) {
                        Native.nativeEvent(h, rev, nodeId, gen, wireKind, "", nowMs())
                        drainOwner()
                    }
                }
            },
            suppressFocusRestore = {
                targetCanvas == canvasView && ::dialogHost.isInitialized && dialogHost.hasDesiredOpenDialog()
            },
        )

    private fun dispatchPressOnOwner(rev: Long, node: Int, gen: Int) {
        checkInputFrame()
        owner.execute {
            val h = sessionHandle; if (h == 0L) return@execute
            externalLink.dispatchPress(this, appHandle, h, rev, node, gen, nowMs())
            drainOwner()
        }
    }

    private fun dispatchScrollReportOnOwner(targetCanvas: ExactCanvasView, nodeId: Int, offset: Float) {
        owner.post {
            val h = sessionHandle
            if (h == 0L) return@post
            scrollWakeCount += 1
            Native.scroll(h, nodeId, offset, nowMs())
            val outcome = drainOwner()
            val hadDelta = outcome != DrainOutcome.IDLE
            val lo: Float
            val hi: Float
            if (!hadDelta && Native.quietInterval(h, nodeId, quietScratch)) {
                lo = quietScratch[0]
                hi = quietScratch[1]
            } else {
                lo = Float.POSITIVE_INFINITY
                hi = Float.NEGATIVE_INFINITY
            }
            postOwnerResult {
                if (!activityDestroyed) targetCanvas.onScrollReportComplete(nodeId, hadDelta, lo, hi)
            }
        }
    }

    private fun dispatchGestureCommitOnOwner(
        targetCanvas: ExactCanvasView,
        rev: Long,
        node: Int,
        gen: Int,
        wireKind: Int,
        payload: String,
    ) {
        val settled = if (wireKind == HEIGHT_HANDLE) targetCanvas.heightSettlement(node) else null
        owner.execute {
            val h = sessionHandle
            if (h != 0L) {
                val ok = Native.nativeEvent(h, rev, node, gen, wireKind, payload, nowMs())
                if (wireKind == 17 && !ok) postOwnerResult { targetCanvas.rejectReorderHold() }
                if (settled != null) drainOwnerAndNotifyUi(settled) else drainOwner()
            }
        }
    }

    override fun onStart() {
        super.onStart()
        worldHost.onStart()
        syncAuthFenceAsync()
    }

    override fun onStop() {
        worldHost.onStop()
        super.onStop()
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (EXACT_LOCAL_CALLS && localCalls?.activityResult(requestCode, resultCode, data) == true) return
        super.onActivityResult(requestCode, resultCode, data)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        if (EXACT_LOCAL_CALLS && localCalls?.permissionResult(requestCode, permissions, grantResults) == true) return
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }

    override fun onPause() {
        activityPaused = true
        activityResumed = false
        if (ExactClipboardWriter.selected) clipboard?.setResumed(false)
        if (::canvasView.isInitialized) canvasView.onSurfaceActivityChanged(false)
        if (::dialogHost.isInitialized) dialogHost.onActivityActiveChanged(false)
        deadlineWake.onPause()
        syncBackCallback()
        if (::canvasView.isInitialized) canvasView.cancelPredictiveBackImmediate(clearGestureFence = true)
        if (::fieldHost.isInitialized) fieldHost.clearPredictiveBackTransform()
        if (::dialogHost.isInitialized) dialogHost.onPausePredictiveBack()
        if (::videoHost.isInitialized) videoHost.onPause()
        if (EXACT_LOCAL_CALLS) localCalls?.pauseCalls()
        if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost?.onPauseNativeViewHost()
        worldHost.onPause()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        activityPaused = false
        syncBackCallback()
        if (::dialogHost.isInitialized) dialogHost.onResumePredictiveBack()
        activityResumed = true
        if (ExactClipboardWriter.selected) clipboard?.setResumed(true)
        if (::dialogHost.isInitialized) dialogHost.onActivityActiveChanged(true)
        if (::canvasView.isInitialized) {
            canvasView.onSurfaceActivityChanged(canvasView.isAnnouncementSurfaceActive())
        }
        if (::videoHost.isInitialized) videoHost.onResume()
        if (EXACT_LOCAL_CALLS) localCalls?.resumeCalls()
        if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost?.onResumeNativeViewHost()
        worldHost.onResume()
        deadlineWake.onResume()
        syncDynamicPalette()
        syncAuthFenceAsync()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        worldHost.onWindowFocusChanged(hasFocus)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (::images.isInitialized) {
            images.onTrimMemory(level)
        }
        worldHost.onTrimMemory(level)
    }

    override fun dump(prefix: String, fd: FileDescriptor?, writer: PrintWriter, args: Array<String>?) {
        super.dump(prefix, fd, writer, args)
        writer.print(prefix)
        writer.println("ExactSession: scrollWakes=$scrollWakeCount revision=${scene.revision}")
    }

    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean {
        return worldHost.dispatchKeyEvent(event) || super.dispatchKeyEvent(event)
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        return worldHost.dispatchGenericMotionEvent(event) || super.dispatchGenericMotionEvent(event)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        val appHost = application as? ExactAppHost
        val url = resolveNewIntentUrl(intent, appHost) ?: return
        deliverReuseUrl(url)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        if (EXACT_LOCAL_CALLS) localCalls?.saveRequests(outState)
        outState.putBoolean("exact_primary", isPrimaryWindow)
        outState.putBoolean("exact_rooted", isRootedWindow)
        val h = sessionHandle
        if (h != 0L) {
            try {
                val bytes = owner.submitSync<ByteArray?> {
                    val cur = sessionHandle
                    if (cur == 0L) return@submitSync null
                    try {
                        Native.exportNav(cur)
                    } catch (_: UnsatisfiedLinkError) {
                        null
                    }
                }
                if (bytes != null && bytes.isNotEmpty()) {
                    outState.putByteArray("exact_nav", bytes)
                }
            } catch (_: Throwable) {
            }
        }
    }

    fun deliverReuseUrl(url: String) {
        owner.execute {
            val h = sessionHandle
            if (h != 0L) {
                try {
                    Native.open(h, url, nowMs())
                    drainOwner()
                } catch (_: UnsatisfiedLinkError) {
                }
            }
        }
    }

    private fun syncAuthFenceAsync() {
        owner.execute {
            val h = sessionHandle
            if (h != 0L) {
                try {
                    if (Native.syncAuthFence(h)) {
                        drainOwner()
                    }
                } catch (_: UnsatisfiedLinkError) {
                }
            }
        }
    }

    private fun createBackCallback(gen: Int): OnBackInvokedCallback {
        if (ExactPredictiveBack.ENABLED && Build.VERSION.SDK_INT >= 34) {
            return Api34PredictiveBack.create(
                onStarted = { edge, touchY ->
                    if (gen != backCallbackGen || !backCallbackRegistered) return@create
                    canvasView.onPredictiveBackStarted(
                        edge,
                        touchY,
                        ::dialogHost.isInitialized && dialogHost.hasOpenDialog(),
                    )
                },
                onProgressed = { progress, edge, touchY ->
                    if (gen != backCallbackGen || !backCallbackRegistered) return@create
                    canvasView.onPredictiveBackProgressed(progress, edge, touchY)
                },
                onCancelled = {
                    if (gen != backCallbackGen || !backCallbackRegistered) return@create
                    canvasView.onPredictiveBackCancelled()
                },
                onInvoked = {
                    if (gen != backCallbackGen || !backCallbackRegistered) return@create
                    dispatchInvokedBack()
                },
            )
        }
        return OnBackInvokedCallback {
            if (gen != backCallbackGen || !backCallbackRegistered) return@OnBackInvokedCallback
            dispatchInvokedBack()
        }
    }

    private fun dispatchInvokedBack() {
        if (::dialogHost.isInitialized && dialogHost.hasOpenDialog()) {
            canvasView.cancelPredictiveBackImmediate(clearGestureFence = true)
            return
        }
        val token = canvasView.onPredictiveBackInvoked()
        if (token == 0L) return
        val expectedVisit = canvasView.lastPredictiveBackExpectedVisit()
        owner.execute {
            val h = sessionHandle
            if (h != 0L) {
                Native.back(h, nowMs(), expectedVisit)
            }
            drainOwnerAndNotifyUi {
                canvasView.onPredictiveBackCommitSettled(
                    token,
                    ::dialogHost.isInitialized && dialogHost.hasOpenDialog(),
                )
            }
        }
    }

    private fun syncBackCallback() {
        if (Build.VERSION.SDK_INT < 33) return
        val shouldIntercept = !activityPaused && scene.predictiveBackEnabled()
        if (shouldIntercept && !backCallbackRegistered) {
            val gen = ++backCallbackGen
            val cb = createBackCallback(gen)
            backCallback = cb
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
            backCallbackRegistered = true
        } else if (!shouldIntercept && backCallbackRegistered) {
            // Bump generation BEFORE unregistering so any late async callback posted by
            // WindowOnBackInvokedDispatcher from the retired registration is ignored.
            backCallbackGen++
            if (ExactPredictiveBack.ENABLED && ::canvasView.isInitialized) {
                canvasView.onPredictiveBackCallbackUnregistered()
            }
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
            backCallback = null
            backCallbackRegistered = false
        }
    }

    private fun isNightMode(config: Configuration): Boolean =
        (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    @Suppress("DEPRECATION")
    private fun applyEdgeToEdge(dark: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
        }
        if (Build.VERSION.SDK_INT < 35) {
            window.statusBarColor = Color.TRANSPARENT
            window.navigationBarColor = Color.TRANSPARENT
        }
        if (Build.VERSION.SDK_INT >= 29) {
            window.isNavigationBarContrastEnforced = false
        }
        window.decorView.setBackgroundColor(themeState.surfaceArgb(dark))
    }

    private fun syncDynamicPalette() {
        if (themeState.updateFrom(this)) {
            applyThemeUpdate(darkMode, paletteChanged = true)
        }
    }

    private fun applyThemeUpdate(nextDark: Boolean, paletteChanged: Boolean) {
        val darkChanged = nextDark != darkMode
        if (!darkChanged && !paletteChanged) return
        darkMode = nextDark
        if (::canvasView.isInitialized) {
            if (darkChanged) canvasView.isDarkMode = nextDark
            canvasView.invalidate()
        }
        if (!windowBgCleared) {
            window.decorView.setBackgroundColor(themeState.surfaceArgb(nextDark))
        }
        if (::dialogHost.isInitialized) {
            dialogHost.onThemeChanged(nextDark)
        }
        if (darkChanged) applySystemBarAppearance(nextDark)
        paddedWindow?.let(::padSafeArea)
        owner.execute {
            val h = sessionHandle
            if (h == 0L) return@execute
            var changed = false
            if (darkChanged && Native.setDark(h, nextDark)) changed = true
            if (paletteChanged && themeState.applyToSession(h)) changed = true
            if (changed) drainOwner()
        }
    }

    @Suppress("DEPRECATION")
    private fun applySystemBarAppearance(dark: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(if (dark) 0 else mask, mask)
        } else {
            val decor = window.decorView
            decor.systemUiVisibility = computeLegacySystemBarVisibility(decor.systemUiVisibility, dark)
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        maybeResize(lastWindow.width, lastWindow.height)
        val nextDark = isNightMode(newConfig)
        val paletteChanged = themeState.updateFrom(this)
        applyThemeUpdate(nextDark, paletteChanged)
        scene.tier2.onConfigChanged(
            newConfig.fontScale,
            newConfig.locales.toLanguageTags(),
            owner,
            { sessionHandle },
        ) { _ ->
            drainOwner()
        }
    }

    @Deprecated("Back fallback for API < 33")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        // Pre-API 33 devices rely on onBackPressed(); only intercept when the active stack can
        // actually pop or dismiss a modal, otherwise delegate to super so users exit cleanly.
        if (::dialogHost.isInitialized && dialogHost.hasOpenDialog()) return
        if (!shouldInterceptBack(scene.predictiveBackEnabled())) {
            super.onBackPressed()
            return
        }
        dispatchInvokedBack()
    }

    // A plan without `viewport-fit="cover"` is laid out inside the system bars, as on iOS:
    // the session sees the safe size and no insets (set on the owner thread, which reads it),
    // and the root's padding places the canvas and native fields in the same rectangle.
    // A revision can change the plan's `viewport-fit`, so it is read again after each delta.
    // Only the owner thread reads the session. Each resize posts its matching padding.
    private var inSafeArea = false
    private lateinit var sized: WindowSample
    private var paddedWindow: WindowSample? = null

    private fun resizeSession(h: Long) {
        val z = sized
        val bottom = Native.resizeWindow(
            h, z.width, z.height, z.font, z.top, z.right, z.bottom, z.left, z.keyboard, nowMs(),
        )
        if (inSafeArea && bottom.isFinite()) postOwnerResult { padSafeArea(z.copy(bottom = bottom)) }
    }

    // Whether the plan moved between cover and the safe area; if so the session is resized
    // and the root padded or unpadded to match, and the caller drains the new revision.
    private fun syncViewportFit(h: Long): Boolean {
        val safe = !Native.viewportCover(h)
        if (safe == inSafeArea) return false
        inSafeArea = safe
        resizeSession(h)
        if (!safe) postOwnerResult { unpadSafeArea() }
        return true
    }

    private fun padSafeArea(sample: WindowSample) {
        val d = resources.displayMetrics.density
        paddedWindow = sample
        rootLayout.setBackgroundColor(themeState.safeAreaArgb(darkMode))
        rootLayout.setPadding(
            (sample.left * d).roundToInt(),
            (sample.top * d).roundToInt(),
            (sample.right * d).roundToInt(),
            (sample.bottom * d).roundToInt(),
        )
    }

    private fun unpadSafeArea() {
        paddedWindow = null
        rootLayout.background = null
        rootLayout.setPadding(0, 0, 0, 0)
    }

    private fun sampleWindow(width: Float, height: Float): WindowSample {
        val dm = resources.displayMetrics
        // Android 14+ converts sp on a curve. The session takes the resulting size in dp.
        val font = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 16f, dm) / dm.density
        return WindowSample(width, height, font, insetTopDp, insetRightDp, insetBottomDp, insetLeftDp, keyboardDp)
    }

    private fun maybeResize(widthDp: Float, heightDp: Float) {
        val sample = sampleWindow(widthDp, heightDp)
        if (sample == lastWindow) return
        lastWindow = sample
        owner.execute {
            sized = sample
            val h = sessionHandle
            if (h != 0L) {
                resizeSession(h)
                drainOwner()
            }
        }
    }

    private fun flushDeferredUiCallbacksThrough(seq: Long) {
        while (deferredUiCallbacks.isNotEmpty() && deferredUiCallbacks.first().targetSeq <= seq) {
            deferredUiCallbacks.removeFirst().action()
        }
    }

    private fun dispatchSettledWaiters(ready: ArrayList<() -> Unit>) {
        if (ready.isEmpty()) return
        postOwnerResult {
            if (activityDestroyed) return@postOwnerResult
            for (i in 0 until ready.size) {
                ready[i]()
            }
        }
    }

    private fun releaseOwnerSettleWaitersOnDelta(settledFlightSeq: Long, newFlightSeq: Long) {
        val waiters = ownerSettleWaiters ?: return
        if (waiters.isEmpty() || settledFlightSeq <= 0L) return
        val ready = ArrayList<() -> Unit>(waiters.size)
        var i = 0
        while (i < waiters.size) {
            val w = waiters[i]
            if (w.targetAckSeq <= settledFlightSeq) {
                if (w.followUpAllowed) {
                    // Allow at most one follow-up flight so post-ack imperative dialog commands
                    // (e.g., `close()` inside a `cancel` handler) settle before notifying UI,
                    // while continuous unrelated publications never stall a waiter indefinitely.
                    w.targetAckSeq = newFlightSeq
                    w.followUpAllowed = false
                    i++
                } else {
                    ready.add(w.action)
                    waiters.removeAt(i)
                }
            } else {
                i++
            }
        }
        dispatchSettledWaiters(ready)
    }

    private fun releaseOwnerSettleWaitersOnNoDelta(settledFlightSeq: Long, idleNow: Boolean) {
        val waiters = ownerSettleWaiters ?: return
        if (waiters.isEmpty()) return
        val ready = ArrayList<() -> Unit>(waiters.size)
        var i = 0
        while (i < waiters.size) {
            val w = waiters[i]
            if (idleNow || (settledFlightSeq > 0L && w.targetAckSeq <= settledFlightSeq)) {
                ready.add(w.action)
                waiters.removeAt(i)
            } else {
                i++
            }
        }
        dispatchSettledWaiters(ready)
    }

    private fun drainOwnerAndNotifyUi(onUiSettled: () -> Unit) {
        val h = sessionHandle
        val outcome = if (h != 0L) drainOwner() else DrainOutcome.IDLE
        val curInFlight = if (h != 0L) Native.inFlightSeq(h) else 0L
        if (outcome == DrainOutcome.IDLE && curInFlight == 0L) {
            postOwnerResult {
                if (!activityDestroyed) onUiSettled()
            }
        } else {
            val targetSeq = if (outcome == DrainOutcome.DELTA) curInFlight else maxOf(curInFlight, lastIssuedFlightSeq) + 1L
            val list = ownerSettleWaiters ?: ArrayList<OwnerSettleWaiter>(2).also { ownerSettleWaiters = it }
            list.add(OwnerSettleWaiter(targetSeq, followUpAllowed = true, action = onUiSettled))
        }
    }

    private fun drainOwner(settledFlightSeq: Long = 0L): DrainOutcome {
        val h = sessionHandle
        if (h == 0L) return DrainOutcome.IDLE
        val delta = if (SCREEN_WAKE) takeWakeDelta(h) else Native.takeDelta(h)
        val flightSeq = if (delta != null) Native.inFlightSeq(h) else 0L
        if (flightSeq > lastIssuedFlightSeq) lastIssuedFlightSeq = flightSeq
        val err = Native.lastError(h)
        if (err.isNotEmpty()) {
            android.util.Log.w("Exact", "session error: $err")
        }
        val aborted = try {
            Native.takeAbortedHttp(h)
        } catch (_: UnsatisfiedLinkError) {
            null
        }
        if (aborted != null) {
            val abuf = ByteBuffer.wrap(aborted).order(ByteOrder.LITTLE_ENDIAN)
            if (abuf.remaining() >= 4) {
                val n = abuf.int
                repeat(n.coerceAtMost(abuf.remaining() / 8)) {
                    httpCoordinator.abortOnOwner(abuf.long)
                }
            }
        }
        if (EXACT_LOCAL_CALLS) localCalls?.drainCalls(h, owner, { sessionHandle }, ::nowMs, Native.inFlightSeq(h) != 0L) { drainOwner() }
        val reqs = Native.takeHttpRequests(h)
        if (reqs != null) {
            httpCoordinator.tracker.noteInitialHttp()
            for (r in HttpTransport.decodeRequestsFrame(reqs)) dispatchHttp(r.id, r.method, r.url, r.headers, r.body)
        }
        val intents = try {
            Native.takeWindowIntents(h)
        } catch (_: UnsatisfiedLinkError) {
            null
        }
        if (isPrimaryWindow && !isRootedWindow) {
            val kept = try {
                Native.takeKept(h)
            } catch (_: UnsatisfiedLinkError) {
                null
            }
            if (kept != null && kept.isNotEmpty()) {
                keptStore.writeAsync(windowSessionId, kept)
            }
        }
        if (intents != null) {
            dispatchWindowIntents(this, intents, appHandle, isPrimaryWindow)
        }
        if (ExactClipboardWriter.selected) clipboard?.drain()
        worldPostQueue.drainOnOwner(h, worldHost) {
            postOwnerResult {
                if (activityDestroyed || !::canvasView.isInitialized) {
                    owner.execute { worldPostQueue.clearRetryScheduled() }
                } else {
                    canvasView.postOnAnimation {
                        owner.execute {
                            worldPostQueue.clearRetryScheduled()
                            if (sessionHandle != 0L && worldPostQueue.isNotEmpty()) drainOwner()
                        }
                    }
                }
            }
        }
        if (delta != null && syncViewportFit(h)) owner.scheduleDrain { drainOwner() }
        deadlineWake.syncOnOwner(h)
        val settled = httpCoordinator.tracker.isSettled(hasNewRequests = reqs != null)
        if (delta != null) {
            val headerBuf = ByteBuffer.wrap(delta).order(ByteOrder.LITTLE_ENDIAN)
            val rev = if (delta.size >= 13) headerBuf.long else 0L
            val gen = if (delta.size >= 13) headerBuf.int else 0
            val whole = if (delta.size >= 13) headerBuf.get().toInt() != 0 else true
            postOwnerResult {
                if (activityDestroyed) return@postOwnerResult
                canvasView.syncAccessibilityTrackingBeforeDelta()
                if (::dialogHost.isInitialized) dialogHost.syncAccessibilityTrackingBeforeDelta()
                val nvHost = if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost else null
                var applied = try {
                    scene.applyDelta(delta)
                    true
                } catch (e: Throwable) {
                    android.util.Log.e("Exact", "scene applyDelta failed seq=$flightSeq rev=$rev gen=$gen whole=$whole", e)
                    if (::canvasView.isInitialized) canvasView.cancelPredictiveBackImmediate()
                    if (::dialogHost.isInitialized) dialogHost.cancelPredictiveBackImmediate()
                    if (EXACT_NATIVE_VIEWS_ENABLED && nvHost != null) {
                        nvHost.runNativeViewDecodeFailureReset { scene.resetOnDecodeFailure() }
                    } else {
                        scene.resetOnDecodeFailure()
                    }
                    syncBackCallback()
                    if (whole || consecutiveDecodeFailures >= 1) {
                        throw e
                    }
                    consecutiveDecodeFailures++
                    false
                }
                if (applied && nvHost != null) {
                    val err = nvHost.publishNativeViewScene(
                        rev = rev,
                        whole = whole,
                        onCanvasUpdated = { canvasView.syncGesturesFromScene() },
                        onSyncDialogs = { if (::dialogHost.isInitialized) dialogHost.sync(darkMode) },
                    )
                    if (err != null) {
                        if (::canvasView.isInitialized) canvasView.cancelPredictiveBackImmediate()
                        if (::dialogHost.isInitialized) dialogHost.cancelPredictiveBackImmediate()
                        syncBackCallback()
                        if (whole || consecutiveDecodeFailures >= 1) throw err
                        consecutiveDecodeFailures++
                        applied = false
                    }
                }
                if (applied) {
                    consecutiveDecodeFailures = 0
                    syncSceneImages()
                    if (::videoHost.isInitialized) {
                        videoHost.sync()
                    }
                    if (nvHost == null) {
                        // Preserve exact plain-app publication order (images -> video -> gestures
                        // -> dialogs -> fields) when native views are compiled out.
                        canvasView.syncGesturesFromScene()
                        if (::dialogHost.isInitialized) dialogHost.sync(darkMode)
                    }
                    if (scene.editableChanged || scene.editableIds.isNotEmpty()) {
                        syncNativeFields()
                    }
                    if (!windowBgCleared && scene.roots.isNotEmpty()) {
                        windowBgCleared = true
                        window.setBackgroundDrawable(null)
                    }
                    canvasView.onSceneUpdated()
                    if (ExactPredictiveBack.ENABLED) {
                        canvasView.onPredictiveBackSceneUpdated(
                            ::dialogHost.isInitialized && dialogHost.hasOpenDialog(),
                        )
                    }
                    if (scene.entriesChanged) {
                        scene.entriesChanged = false
                        syncBackCallback()
                    }
                    flushDeferredUiCallbacksThrough(flightSeq)
                    if (!reportedFullyDrawn && settled && scene.roots.isNotEmpty()) {
                        reportedFullyDrawn = true
                        canvasView.postOnAnimation {
                            if (activityDestroyed) return@postOnAnimation
                            try {
                                reportFullyDrawn()
                            } catch (_: Throwable) {
                            }
                        }
                    }
                    val targets = if (EXACT_LOCAL_CALLS && EXACT_NATIVE_VIEWS_ENABLED) {
                        nativeViewHost?.captureCommandTargets()
                    } else null
                    owner.post {
                        val cur = sessionHandle
                        if (cur != 0L) {
                            val ok = Native.acknowledgeDelta(cur, flightSeq, rev, gen)
                            check(ok) { "failed to acknowledge live flight $flightSeq rev=$rev gen=$gen" }
                            if (EXACT_LOCAL_CALLS) localCalls?.publishTargets(targets)
                            drainOwner(settledFlightSeq = flightSeq)
                        }
                    }
                    if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost?.flushPendingNativeViewEvents()
                } else {
                    owner.post {
                        val cur = sessionHandle
                        if (cur != 0L) {
                            val ok = Native.refuseDelta(cur, flightSeq, rev, gen)
                            check(ok) { "failed to refuse live flight $flightSeq rev=$rev gen=$gen" }
                            if (EXACT_LOCAL_CALLS) localCalls?.publishTargets(null)
                            drainOwner(settledFlightSeq = flightSeq)
                        }
                    }
                }
            }
            releaseOwnerSettleWaitersOnDelta(settledFlightSeq, flightSeq)
            return DrainOutcome.DELTA
        }
        val withheld = Native.hasPendingRevision(h)
        if (!withheld && settledFlightSeq > 0L) {
            val releaseSeq = settledFlightSeq + 1L
            postOwnerResult {
                if (!activityDestroyed) {
                    flushDeferredUiCallbacksThrough(releaseSeq)
                }
            }
        }
        if (ownerSettleWaiters?.isNotEmpty() == true) {
            val idleNow = !withheld && Native.inFlightSeq(h) == 0L
            releaseOwnerSettleWaitersOnNoDelta(settledFlightSeq, idleNow)
        }
        if (!withheld && settled && !reportedFullyDrawn) {
            // Kept commit-0 hydrated scene may match the live refresh identically (no scene delta
            // on refresh); still reportFullyDrawn() once initial HTTP finishes (`LLP 1240.002` D4).
            postOwnerResult {
                if (!activityDestroyed && !reportedFullyDrawn && scene.roots.isNotEmpty()) {
                    reportedFullyDrawn = true
                    canvasView.postOnAnimation {
                        if (activityDestroyed) return@postOnAnimation
                        try {
                            reportFullyDrawn()
                        } catch (_: Throwable) {
                        }
                    }
                }
            }
        }
        return if (withheld) DrainOutcome.WITHHELD else DrainOutcome.IDLE
    }

    private fun syncSceneImages() {
        val density = resources.displayMetrics.density
        val vpW = if (lastWindow.width > 0f) lastWindow.width else resources.displayMetrics.widthPixels / density
        val vpH = if (lastWindow.height > 0f) lastWindow.height else resources.displayMetrics.heightPixels / density
        val openCheck: (Int) -> Boolean = if (::dialogHost.isInitialized) dialogHost::isDialogOpen else { _ -> false }
        syncSceneImageDemands(scene, images, density, vpW, vpH, openCheck)
    }

    private fun dispatchHttp(
        id: Long,
        method: String,
        url: String,
        headers: List<Pair<String, String>>,
        body: ByteArray,
    ) {
        val scheduleOnOwner: (() -> Unit) -> Unit = { task ->
            owner.execute {
                if (sessionHandle == 0L) httpCoordinator.tracker.clear() else task()
            }
        }
        val preloaded = preloadCache.take(method, url, headers, body)
        if (preloaded != null) {
            httpCoordinator.dispatchPreloaded(
                id = id,
                future = preloaded,
                scheduleOwner = scheduleOnOwner,
                onAfterReply = { drainOwner() },
            )
            return
        }
        val priority = if (method.equals("GET", true) || method.equals("HEAD", true)) {
            HTTP_PRIORITY_NORMAL
        } else {
            HTTP_PRIORITY_HIGH
        }
        httpCoordinator.dispatch(
            id = id,
            method = method,
            url = preloadCache.rewriteOrigin(url),
            headers = headers,
            body = body,
            maxBytes = API_BODY_CEILING_BYTES,
            priority = priority,
            scheduleOwner = scheduleOnOwner,
            onAfterReply = { drainOwner() },
        )
    }

    /**
     * Synchronize only live editable nodes (`O(#editable * depth)`) via `ExactFieldHost`
     * (`LLP 1246.000` D4).
     */
    private fun syncNativeFields() {
        if (::fieldHost.isInitialized) {
            fieldHost.sync(darkMode)
        }
    }

    private fun nowMs(): Long = (SystemClock.uptimeMillis() - bootStartMs).coerceAtLeast(0L)

    override fun onDestroy() {
        scene.layoutMotion.clear()
        deadlineWake.onDestroy()
        if (::dialogHost.isInitialized) dialogHost.onDestroy()
        if (EXACT_LOCAL_CALLS) localCalls?.closeCalls()
        if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewHost?.onDestroyNativeViewHost()
        if (::videoHost.isInitialized) {
            if (EXACT_NATIVE_VIEWS_ENABLED) canvasView.setVideoTransformListener(null)
            videoHost.onDestroy()
        }
        worldHost.onDestroy()
        foldBridge?.stop()
        foldBridge = null
        if (Build.VERSION.SDK_INT >= 33 && backCallbackRegistered) {
            backCallbackGen++
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
            backCallback = null
            backCallbackRegistered = false
        }
        if (windowSessionId != 0L) {
            (application as? ExactAppHost)?.unregisterActivity(windowSessionId)
        }
        activityDestroyed = true
        if (framePending) canvasView.removeCallbacks(presentInput)
        if (::keptStore.isInitialized) keptStore.shutdown()
        if (::canvasView.isInitialized) {
            canvasView.cancelPredictiveBackImmediate(clearGestureFence = true)
            canvasView.destroyGestures()
        }
        if (::fieldHost.isInitialized) fieldHost.clearPredictiveBackTransform()
        owner.close {
            ownerSettleWaiters?.clear()
            if (::preloadCache.isInitialized) preloadCache.finishLaunch()
            if (::httpCoordinator.isInitialized) httpCoordinator.tracker.clear()
            val h = sessionHandle
            sessionHandle = 0L
            if (h != 0L) Native.destroy(h)
        }
        if (::httpTransport.isInitialized) httpTransport.shutdown()
        if (::images.isInitialized) images.shutdown()
        super.onDestroy()
    }

    internal companion object {
        const val EXTRA_EXACT_URL = "exact_url"
        const val EXTRA_EXACT_ROOTED = "exact_rooted"
        const val EXTRA_INTERNAL_TOKEN = "exact_launch_token"
        const val NATIVE_EVENT_FOCUS = 4
        const val NATIVE_EVENT_BLUR = 5
        val SAFE_AREA_INSET_TYPES: Int
            get() = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()

        fun unionInsetPx(systemPx: Int, cutoutPx: Int): Int = maxOf(systemPx, cutoutPx)

        fun shouldInterceptBack(predictiveBackEnabled: Boolean): Boolean = predictiveBackEnabled

        fun shouldDispatchFieldEdit(
            composing: Boolean,
            value: String,
            lastDispatched: String?,
        ): Boolean = !composing && value != lastDispatched

        fun shouldSyncFieldText(
            hasFocus: Boolean,
            composing: Boolean,
            currentText: String,
            nodeText: String,
        ): Boolean = !hasFocus && !composing && currentText != nodeText

        @Suppress("DEPRECATION")
        fun computeLegacySystemBarVisibility(currentFlags: Int, dark: Boolean): Int {
            val lightMask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            return if (dark) currentFlags and lightMask.inv() else currentFlags or lightMask
        }
    }
}
