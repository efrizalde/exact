package exact.android

internal fun testNativeViewAndVideoGeometryProjectionParity() {
    fun buildScene(leafKind: Int): SceneState {
        val s = SceneState()
        s.roots = intArrayOf(1)
        s.nodes[1] = SceneNode(1).apply {
            width = 400f
            height = 800f
            children = intArrayOf(2, 5, 6)
        }
        s.nodes[2] = SceneNode(2).apply {
            parentId = 1
            x = 12f
            y = 20f
            width = 240f
            height = 180f
            opacity = 0.85f
            flags = FLAG_SCROLLS
            scrollX = 15f
            scrollY = 25f
            children = intArrayOf(3, 4)
        }
        s.nodes[3] = SceneNode(3).apply {
            parentId = 2
            kind = leafKind
            x = 30f
            y = 40f
            width = 160f
            height = 120f
            opacity = 0.9f
        }
        s.nodes[4] = SceneNode(4).apply {
            parentId = 2
            kind = leafKind
            x = 30f
            y = 500f
            width = 100f
            height = 60f
        }
        s.nodes[5] = SceneNode(5).apply {
            parentId = 1
            kind = leafKind
            x = 10f
            y = 260f
            width = 120f
            height = 80f
            flags = FLAG_COVERED
        }
        s.nodes[6] = SceneNode(6).apply {
            parentId = 1
            kind = leafKind
            x = 10f
            y = 360f
            width = 120f
            height = 80f
        }
        return s
    }

    val transforms = HashMap<Int, GestureController.TransformState>()
    transforms[2] = GestureController.TransformState().apply {
        tx = 8f
        ty = -4f
        scale = 1.1f
        opacity = 0.95f
    }
    transforms[3] = GestureController.TransformState().apply {
        tx = 5f
        ty = 10f
        scale = 0.8f
    }
    transforms[6] = GestureController.TransformState().apply {
        heightOverride = 0f
    }
    val tf: (Int) -> GestureController.TransformState? = { transforms[it] }

    val videoScene = buildScene(KIND_VIDEO)
    val nvScene = buildScene(KIND_NATIVE_VIEW)
    val ids = setOf(3, 4, 5, 6)
    val ancestors = computeNativeViewAncestorsGeometry(nvScene, ids)

    val videoOrder = ArrayList<Int>()
    ExactVideoHost.collectVideoPaintOrder(videoScene, ids, ancestors, videoOrder)
    val nvOrder = ArrayList<Int>()
    collectNativeViewPaintOrderGeometry(nvScene, ids, ancestors, nvOrder)
    requireHybridEquals(videoOrder, nvOrder, "video and native-view paint order match")

    fun assertClose(expected: Float, actual: Float, label: String) {
        requireHybridTrue(kotlin.math.abs(expected - actual) <= 1e-4f) {
            "$label: expected <$expected>, got <$actual>"
        }
    }
    val vp3 = requireNotNull(ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes[3]!!, transformFor = tf))
    val np3 = requireNotNull(projectNativeViewGeometryCore(nvScene, nvScene.nodes[3]!!, transformFor = tf))
    assertClose(vp3.leftDp, np3.leftDp, "leftDp parity")
    assertClose(vp3.topDp, np3.topDp, "topDp parity")
    assertClose(vp3.widthDp, np3.widthDp, "widthDp parity")
    assertClose(vp3.heightDp, np3.heightDp, "heightDp parity")
    assertClose(vp3.visLeft, np3.visLeft, "visLeft parity")
    assertClose(vp3.visTop, np3.visTop, "visTop parity")
    assertClose(vp3.visRight, np3.visRight, "visRight parity")
    assertClose(vp3.visBottom, np3.visBottom, "visBottom parity")
    assertClose(vp3.localClipLeftDp, np3.localClipLeftDp, "localClipLeftDp parity")
    assertClose(vp3.localClipTopDp, np3.localClipTopDp, "localClipTopDp parity")
    assertClose(vp3.localClipRightDp, np3.localClipRightDp, "localClipRightDp parity")
    assertClose(vp3.localClipBottomDp, np3.localClipBottomDp, "localClipBottomDp parity")
    assertClose(vp3.alpha, np3.alpha, "alpha parity")
    assertClose(vp3.scale, np3.scale, "scale parity")
    assertClose(vp3.rotationDeg, np3.rotationDeg, "rotationDeg parity")

    for (culledId in intArrayOf(4, 5, 6)) {
        requireHybridEquals(
            null,
            ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes[culledId]!!, transformFor = tf),
            "video culled node $culledId",
        )
        requireHybridEquals(
            null,
            projectNativeViewGeometryCore(nvScene, nvScene.nodes[culledId]!!, transformFor = tf),
            "native-view culled node $culledId",
        )
    }

    for (scene in listOf(videoScene, nvScene)) {
        scene.nodes.getValue(2).layoutSample = doubleArrayOf(20.0, 30.0, 220.0, 170.0)
        scene.nodes.getValue(3).layoutSample = doubleArrayOf(45.0, 55.0, 130.0, 100.0)
    }
    val shown = requireNotNull(projectNativeViewGeometryCore(nvScene, nvScene.nodes.getValue(3), transformFor = { null }))
    val video = requireNotNull(ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes.getValue(3), transformFor = { null }))
    assertClose(50f, shown.leftDp, "native view uses the displayed position through a scrolling parent")
    assertClose(60f, shown.topDp, "displayed top")
    assertClose(130f, shown.widthDp, "displayed width")
    assertClose(100f, shown.heightDp, "displayed height")
    assertClose(shown.leftDp, video.leftDp, "video follows the displayed frame")
    assertClose(shown.widthDp, video.widthDp, "video follows the displayed width")

    // Incoming route native-view conflict detection matches outgoing conflict fencing.
    val pbScene = SceneState().apply {
        roots = intArrayOf(1)
        nodes[1] = SceneNode(1).apply {
            width = 400f
            height = 800f
            children = intArrayOf(2, 3)
        }
        nodes[2] = SceneNode(2).apply {
            parentId = 1
            width = 400f
            height = 800f
            flags = FLAG_COVERED
            children = intArrayOf(4)
        }
        nodes[3] = SceneNode(3).apply {
            parentId = 1
            width = 400f
            height = 800f
        }
        nodes[4] = SceneNode(4).apply {
            parentId = 2
            kind = KIND_NATIVE_VIEW
            width = 200f
            height = 100f
        }
        val e1 = SceneEntry(1L, 2, 1, 0f, 0f, 0, 0, 0, 0, true, false, false, isBackTop = false, isBackIncoming = true)
        val e2 = SceneEntry(2L, 3, 1, 0f, 0f, 1, 0, 0, 0, true, false, false, isBackTop = true)
        entries.add(e1)
        entries.add(e2)
        entryByNode[2] = e1
        entryByNode[3] = e2
    }
    val pbAncestors = computeNativeViewAncestorsGeometry(pbScene, setOf(4))
    val pb = PredictiveBackController()
    requireHybridEquals(true, pb.onStarted(pbScene, ExactPredictiveBack.EDGE_LEFT, 100f, false, false), "pb started")
    requireHybridEquals(true, pb.anyIncomingMatches { pbAncestors.contains(it) }, "incoming native-view ancestor detected")
    requireHybridEquals(false, pb.anyIncomingMatches { it == 3 }, "outgoing node is not incoming")

    // Strict native-view occlusion ignores rounded or translucent overlays and honours opaque unrounded ones.
    val occScene = SceneState().apply {
        trackNativeViews = true
        roots = intArrayOf(1)
        nodes[1] = SceneNode(1).apply {
            width = 300f
            height = 300f
            children = intArrayOf(2, 3)
        }
        nodes[2] = SceneNode(2).apply {
            parentId = 1
            kind = KIND_NATIVE_VIEW
            width = 100f
            height = 100f
        }
        nodes[3] = SceneNode(3).apply {
            parentId = 1
            width = 100f
            height = 100f
            bgColor = 0xFF000000.toInt()
            radiusTL = 12f
        }
    }
    val cover = occScene.nodes[3]!!
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "rounded overlay must not hide native view behind punched canvas",
    )
    cover.radiusTL = 0f
    cover.bgColor = 0xF5000000.toInt()
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "translucent alpha-245 overlay must not hide native view",
    )
    cover.bgColor = 0xFF000000.toInt()
    cover.width = 99f
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "99dp overlay must not hide 100dp native view under strict containment tolerance",
    )
    cover.width = 100f
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "fully opaque unrounded pointer-auto overlay hides covered native view",
    )
    cover.textFlags = 32 // pointer-events: none
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "fully opaque pointer-events:none overlay must not hide interactive native view",
    )
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = false),
        "visual-only occlusion still recognises opaque pointer-events:none overlay",
    )
    occScene.nodes[4] = SceneNode(4).apply {
        parentId = 3
        width = 100f
        height = 100f
        bgColor = 0xFF000000.toInt()
    }
    cover.children = intArrayOf(4)
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "opaque pointer-events:auto child inside pointer-events:none parent still occludes",
    )
}

internal fun testFieldReveal() {
    val scene = SceneState()
    fun port(id: Int, height: Float) = SceneNode(id).also {
        it.flags = FLAG_SCROLLS
        it.height = height
        it.contentHeight = 700f
        scene.nodes[id] = it
    }
    val outer = port(1, 700f)
    val inner = port(2, 600f).apply {
        parentId = 1
        y = 100f
    }
    val field = SceneNode(3).apply {
        kind = KIND_FIELD
        parentId = 2
        width = 240f
        y = 540f
        height = 40f
    }
    scene.nodes[3] = field
    val focus = FieldFocus(3, field.generation)
    fun reveal(): Boolean {
        scene.revision++
        return focus.reveal(scene, 0) { node, y -> node.moveScroll(node.scrollX, y) }
    }
    check(!reveal())
    inner.height = 300f
    outer.height = 380f
    check(reveal())
    requireHybridEquals(280f, inner.scrollY, "inner viewport reveals the bottom edge")
    requireHybridEquals(20f, outer.scrollY, "outer viewport uses the new inner offset")

    inner.scrollY = 32f
    check(!reveal() && inner.scrollY == 32f)
    inner.height = 280f
    check(reveal() && inner.scrollY == 300f)
    field.generation++
    inner.height = 260f
    check(!reveal() && inner.scrollY == 300f)
}
