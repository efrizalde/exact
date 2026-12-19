package exact.android

import android.graphics.Matrix
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * Per-sync parent-child occlusion index preventing quadratic scans over both non-occluding and
 * disjoint opaque flat sibling lists via 256 dp vertical spatial buckets. Compiled only when
 * native views are enabled (`P9`).
 */
internal class OcclusionSyncCache {
    private class ParentIndex(
        val childPos: HashMap<Int, Int>,
        val allCandidates: IntArray,
        val alwaysCheck: IntArray,
        val cellBuckets: HashMap<Long, IntArray>,
    )

    private class BackdropParentIndex(
        val childPos: HashMap<Int, Int>,
        val allCandidates: IntArray,
        val alwaysCheck: IntArray,
        val cellBuckets: HashMap<Long, IntArray>,
        val minX: FloatArray,
        val minY: FloatArray,
        val maxX: FloatArray,
        val maxY: FloatArray,
        val hasOpaque: BooleanArray,
        val isUnbounded: BooleanArray,
    )

    private val parents = HashMap<Long, ParentIndex>(8)
    private val backdropParents = HashMap<Long, BackdropParentIndex>(8)
    private var lastHiddenReorderRowId: Int = 0
    private var lastBackdropHiddenReorderRowId: Int = 0
    internal var lastBackdropCandidateVisits: Int = 0
    internal var lastBackdropCandidateAttempts: Int = 0
    internal val scratchInv = Matrix()
    internal val scratchPts = FloatArray(8)
    internal val scratchVals = FloatArray(9)
    private val scratchBounds4 = FloatArray(4)
    private val scratchFlags1 = IntArray(1)
    private var occStamp = IntArray(0)
    private var occStampGen: Int = 0
    private var backdropStamp = IntArray(0)
    private var backdropStampGen: Int = 0
    private var backdropMatched = IntArray(16)

    fun clear() {
        parents.clear()
        backdropParents.clear()
        lastBackdropCandidateVisits = 0
        lastBackdropCandidateAttempts = 0
    }

    private fun collectSubtreeSolidBounds(
        scene: SceneState,
        id: Int,
        baseX: Float,
        baseY: Float,
        clipL: Float,
        clipT: Float,
        clipR: Float,
        clipB: Float,
        depth: Int,
        nonInertDepth: Int,
        hasActiveModal: Boolean,
        forAccessibility: Boolean,
        strictOpaqueUnrounded: Boolean,
        requirePointerOpaque: Boolean,
        hiddenReorderRowId: Int,
        transformFor: (Int) -> GestureController.TransformState?,
        outBounds: FloatArray,
    ): Boolean {
        if (hiddenReorderRowId != 0 && id == hiddenReorderRowId) return true
        val gt = transformFor(id)
        if (gt != null && gt.scale <= 0f) return true
        if ((gt != null && (gt.tx != 0f || gt.ty != 0f || gt.scale != 1f || gt.rotateDeg != 0f || !gt.heightOverride.isNaN())) ||
            scene.columnOf(id) != null
        ) {
            return false
        }
        val n = scene.nodes[id] ?: return true
        val skipInert = (forAccessibility || requirePointerOpaque) && n.inert
        if (skipInert && !hasActiveModal) return true
        if (n.isCovered || n.isDialogRoot || n.opacity <= 0f) return true
        val hasArea = n.shownWidth > 0f && n.shownHeight > 0f
        val x0 = baseX + (n.shownX + scene.transforms.dx(n))
        val y0 = baseY + (n.shownY + scene.transforms.dy(n))
        val x1 = x0 + n.shownWidth
        val y1 = y0 + n.shownHeight
        val solid = !skipInert && (!requirePointerOpaque || !n.isPointerNone) && if (strictOpaqueUnrounded) {
            n.kind != KIND_VIDEO &&
                scene.hasOpaqueBackground(n, 255) &&
                n.radiusTL <= 0f && n.radiusTR <= 0f && n.radiusBR <= 0f && n.radiusBL <= 0f
        } else {
            scene.hasOpaqueBackground(n, OPAQUE_ALPHA_THRESHOLD)
        }
        if (hasArea && solid) {
            val tol = if (strictOpaqueUnrounded) 1e-3f else 1f
            val loX = maxOf(x0 - tol, clipL)
            val loY = maxOf(y0 - tol, clipT)
            val hiX = minOf(x1 + tol, clipR)
            val hiY = minOf(y1 + tol, clipB)
            if (hiX >= loX && hiY >= loY) {
                if (loX < outBounds[0]) outBounds[0] = loX
                if (loY < outBounds[1]) outBounds[1] = loY
                if (hiX > outBounds[2]) outBounds[2] = hiX
                if (hiY > outBounds[3]) outBounds[3] = hiY
            }
        }
        val maxNonInertDepth = if (forAccessibility || strictOpaqueUnrounded) MAX_SCENE_DEPTH else 4
        val canDescend = depth < scene.nodes.size && depth < MAX_SCENE_DEPTH && (skipInert || nonInertDepth < maxNonInertDepth)
        if (!canDescend || n.children.isEmpty()) return true
        var nextClipL = clipL
        var nextClipT = clipT
        var nextClipR = clipR
        var nextClipB = clipB
        if (n.isScrollable) {
            if (!hasArea) return true
            if (x0 > nextClipL) nextClipL = x0
            if (y0 > nextClipT) nextClipT = y0
            if (x1 < nextClipR) nextClipR = x1
            if (y1 < nextClipB) nextClipB = y1
        } else if (n.clipEnabled) {
            if (n.clipW <= 0f || n.clipH <= 0f) return true
            val cx0 = x0 + n.clipX
            val cy0 = y0 + n.clipY
            val cx1 = cx0 + n.clipW
            val cy1 = cy0 + n.clipH
            if (cx0 > nextClipL) nextClipL = cx0
            if (cy0 > nextClipT) nextClipT = cy0
            if (cx1 < nextClipR) nextClipR = cx1
            if (cy1 < nextClipB) nextClipB = cy1
        }
        if (nextClipR < nextClipL || nextClipB < nextClipT) return true
        val childBaseX = if (n.isScrollable) x0 - n.scrollX else x0
        val childBaseY = if (n.isScrollable) y0 - n.scrollY else y0
        val nextNonInertDepth = if (skipInert) nonInertDepth else nonInertDepth + 1
        for (c in n.children) {
            if (!collectSubtreeSolidBounds(
                    scene, c, childBaseX, childBaseY, nextClipL, nextClipT, nextClipR, nextClipB,
                    depth + 1, nextNonInertDepth, hasActiveModal, forAccessibility,
                    strictOpaqueUnrounded, requirePointerOpaque, hiddenReorderRowId, transformFor, outBounds,
                )
            ) {
                return false
            }
        }
        return true
    }

    fun forEachLaterCandidate(
        scene: SceneState,
        parentKey: Int,
        rootOverride: Int,
        siblings: IntArray,
        childId: Int,
        parentMatrix: Matrix,
        l: Float,
        t: Float,
        r: Float,
        b: Float,
        hasActiveModal: Boolean,
        transformFor: (Int) -> GestureController.TransformState?,
        forAccessibility: Boolean,
        strictOpaqueUnrounded: Boolean,
        requirePointerOpaque: Boolean,
        hiddenReorderRowId: Int,
        onCandidate: (Int) -> Boolean,
    ): Boolean {
        if (hiddenReorderRowId != lastHiddenReorderRowId) {
            parents.clear()
            lastHiddenReorderRowId = hiddenReorderRowId
        }
        val flagsMask = (if (forAccessibility) 1 else 0) or
            (if (strictOpaqueUnrounded) 2 else 0) or
            (if (requirePointerOpaque) 4 else 0)
        val cacheKey = (parentKey.toLong() shl 32) or ((rootOverride.toLong() and 0x0FFF_FFFFL) shl 4) or flagsMask.toLong()
        val index = parents.getOrPut(cacheKey) {
            val pos = HashMap<Int, Int>(siblings.size * 2)
            val all = IntArray(siblings.size)
            val always = IntArray(siblings.size)
            var allCount = 0
            var alwaysCount = 0
            val bucketLists = HashMap<Long, ArrayList<Int>>()
            for (idx in siblings.indices) {
                val sid = siblings[idx]
                pos[sid] = idx
                scratchBounds4[0] = Float.POSITIVE_INFINITY
                scratchBounds4[1] = Float.POSITIVE_INFINITY
                scratchBounds4[2] = Float.NEGATIVE_INFINITY
                scratchBounds4[3] = Float.NEGATIVE_INFINITY
                val bucketable = collectSubtreeSolidBounds(
                    scene, sid, 0f, 0f,
                    Float.NEGATIVE_INFINITY, Float.NEGATIVE_INFINITY, Float.POSITIVE_INFINITY, Float.POSITIVE_INFINITY,
                    0, 0, hasActiveModal, forAccessibility, strictOpaqueUnrounded, requirePointerOpaque,
                    hiddenReorderRowId, transformFor, scratchBounds4,
                )
                if (!bucketable) {
                    all[allCount++] = idx
                    always[alwaysCount++] = idx
                    continue
                }
                if (scratchBounds4[0] > scratchBounds4[2] || scratchBounds4[1] > scratchBounds4[3]) continue
                all[allCount++] = idx
                val finite = scratchBounds4[0].isFinite() && scratchBounds4[1].isFinite() &&
                    scratchBounds4[2].isFinite() && scratchBounds4[3].isFinite()
                val bx0 = if (finite) floor(scratchBounds4[0] / BUCKET_DP).toInt() else 0
                val bx1 = if (finite) floor(scratchBounds4[2] / BUCKET_DP).toInt() else -1
                val by0 = if (finite) floor(scratchBounds4[1] / BUCKET_DP).toInt() else 0
                val by1 = if (finite) floor(scratchBounds4[3] / BUCKET_DP).toInt() else -1
                val spanX = bx1.toLong() - bx0.toLong() + 1L
                val spanY = by1.toLong() - by0.toLong() + 1L
                if (!finite || bx1 < bx0 || by1 < by0 ||
                    spanX > MAX_SPAN_BUCKETS.toLong() || spanY > MAX_SPAN_BUCKETS.toLong() ||
                    spanX * spanY > MAX_SPAN_CELLS.toLong()
                ) {
                    always[alwaysCount++] = idx
                } else {
                    for (bx in bx0..bx1) {
                        for (by in by0..by1) {
                            bucketLists.getOrPut(packCell(bx, by)) { ArrayList(4) }.add(idx)
                        }
                    }
                }
            }
            val buckets = HashMap<Long, IntArray>(bucketLists.size * 2)
            for ((bk, list) in bucketLists) {
                buckets[bk] = IntArray(list.size) { list[it] }
            }
            ParentIndex(
                childPos = pos,
                allCandidates = if (allCount == all.size) all else all.copyOf(allCount),
                alwaysCheck = if (alwaysCount == always.size) always else always.copyOf(alwaysCount),
                cellBuckets = buckets,
            )
        }
        val myIdx = index.childPos[childId] ?: return false
        if (index.allCandidates.isEmpty()) return false
        parentMatrix.getValues(scratchVals)
        val pureTranslate = scratchVals[Matrix.MSCALE_X] == 1f &&
            scratchVals[Matrix.MSKEW_X] == 0f &&
            scratchVals[Matrix.MSKEW_Y] == 0f &&
            scratchVals[Matrix.MSCALE_Y] == 1f &&
            scratchVals[Matrix.MPERSP_0] == 0f &&
            scratchVals[Matrix.MPERSP_1] == 0f &&
            scratchVals[Matrix.MPERSP_2] == 1f
        if (!pureTranslate) {
            return scanAfter(index.allCandidates, myIdx, siblings, onCandidate)
        }
        val tx = scratchVals[Matrix.MTRANS_X]
        val ty = scratchVals[Matrix.MTRANS_Y]
        val tol = if (strictOpaqueUnrounded) 1e-3f else 1f
        val qx0 = l - tx - tol
        val qy0 = t - ty - tol
        val qx1 = r - tx + tol
        val qy1 = b - ty + tol
        if (!qx0.isFinite() || !qy0.isFinite() || !qx1.isFinite() || !qy1.isFinite()) {
            return scanAfter(index.allCandidates, myIdx, siblings, onCandidate)
        }
        val bx0 = floor(qx0 / BUCKET_DP).toInt()
        val bx1 = floor(qx1 / BUCKET_DP).toInt()
        val by0 = floor(qy0 / BUCKET_DP).toInt()
        val by1 = floor(qy1 / BUCKET_DP).toInt()
        val spanX = bx1.toLong() - bx0.toLong() + 1L
        val spanY = by1.toLong() - by0.toLong() + 1L
        if (bx1 < bx0 || by1 < by0 ||
            spanX > MAX_SPAN_BUCKETS.toLong() || spanY > MAX_SPAN_BUCKETS.toLong() ||
            spanX * spanY > MAX_SPAN_CELLS.toLong()
        ) {
            return scanAfter(index.allCandidates, myIdx, siblings, onCandidate)
        }
        if (scanAfter(index.alwaysCheck, myIdx, siblings, onCandidate)) return true
        if (index.cellBuckets.isEmpty()) return false
        if (bx0 == bx1 && by0 == by1) {
            val arr = index.cellBuckets[packCell(bx0, by0)] ?: return false
            return scanAfter(arr, myIdx, siblings, onCandidate)
        }
        if (occStamp.size < siblings.size) occStamp = IntArray(siblings.size)
        occStampGen++
        if (occStampGen == Int.MAX_VALUE) {
            occStamp.fill(0)
            occStampGen = 1
        }
        val gen = occStampGen
        for (bx in bx0..bx1) {
            for (by in by0..by1) {
                val arr = index.cellBuckets[packCell(bx, by)] ?: continue
                var lo = lowerBound(arr, myIdx)
                while (lo < arr.size) {
                    val idx = arr[lo++]
                    if (occStamp[idx] == gen) continue
                    occStamp[idx] = gen
                    if (onCandidate(siblings[idx])) return true
                }
            }
        }
        return false
    }

    private fun lowerBound(arr: IntArray, afterIdx: Int): Int {
        var lo = 0
        var hi = arr.size
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (arr[mid] <= afterIdx) lo = mid + 1 else hi = mid
        }
        return lo
    }

    private fun scanAfter(
        arr: IntArray,
        afterIdx: Int,
        siblings: IntArray,
        onCandidate: (Int) -> Boolean,
    ): Boolean {
        var i = lowerBound(arr, afterIdx)
        while (i < arr.size) {
            if (onCandidate(siblings[arr[i++]])) return true
        }
        return false
    }

    private fun collectBackdropSubtreeBounds(
        scene: SceneState,
        id: Int,
        baseX: Float,
        baseY: Float,
        clipL: Float,
        clipT: Float,
        clipR: Float,
        clipB: Float,
        parentOpaque: Boolean,
        depth: Int,
        videoUnderlaysEnabled: Boolean,
        hiddenReorderRowId: Int,
        transformFor: (Int) -> GestureController.TransformState?,
        outBounds: FloatArray,
        outFlags: IntArray,
    ): Boolean {
        if (hiddenReorderRowId != 0 && id == hiddenReorderRowId) return true
        val gt = transformFor(id)
        if (gt != null && gt.scale <= 0f) return true
        if ((gt != null && (gt.tx != 0f || gt.ty != 0f || gt.scale != 1f || gt.rotateDeg != 0f || !gt.heightOverride.isNaN())) ||
            scene.columnOf(id) != null
        ) {
            return false
        }
        val n = scene.nodes[id] ?: return true
        val effAlpha = n.opacity * (gt?.opacity ?: 1f)
        if (n.isCovered || n.isDialogRoot || effAlpha <= 0f) return true
        val x0 = baseX + (n.shownX + scene.transforms.dx(n))
        val y0 = baseY + (n.shownY + scene.transforms.dy(n))
        val x1 = x0 + n.shownWidth
        val y1 = y0 + n.shownHeight
        val opaque = scene.hasOpaqueBackground(n, 255)
        val isVideoUnderlay = videoUnderlaysEnabled && n.kind == KIND_VIDEO
        val isUnderlay = n.kind == KIND_NATIVE_VIEW || isVideoUnderlay
        if ((isUnderlay || opaque || (n.bgColor ushr 24) != 0) && n.shownWidth > 0f && n.shownHeight > 0f) {
            val loX = max(x0, clipL)
            val loY = max(y0, clipT)
            val hiX = min(x1, clipR)
            val hiY = min(y1, clipB)
            if (hiX > loX && hiY > loY) {
                if (loX < outBounds[0]) outBounds[0] = loX
                if (loY < outBounds[1]) outBounds[1] = loY
                if (hiX > outBounds[2]) outBounds[2] = hiX
                if (hiY > outBounds[3]) outBounds[3] = hiY
                outFlags[0] = outFlags[0] or 1
                if (!isVideoUnderlay && opaque && effAlpha >= 0.999f && parentOpaque) {
                    outFlags[0] = outFlags[0] or 2
                }
            }
        }
        if (depth + 1 >= MAX_SCENE_DEPTH || n.children.isEmpty()) return true
        var nextClipL = clipL
        var nextClipT = clipT
        var nextClipR = clipR
        var nextClipB = clipB
        if (n.isScrollable) {
            if (x0 > nextClipL) nextClipL = x0
            if (y0 > nextClipT) nextClipT = y0
            if (x1 < nextClipR) nextClipR = x1
            if (y1 < nextClipB) nextClipB = y1
        } else if (n.clipEnabled) {
            val cx0 = x0 + n.clipX
            val cy0 = y0 + n.clipY
            val cx1 = cx0 + n.clipW
            val cy1 = cy0 + n.clipH
            if (cx0 > nextClipL) nextClipL = cx0
            if (cy0 > nextClipT) nextClipT = cy0
            if (cx1 < nextClipR) nextClipR = cx1
            if (cy1 < nextClipB) nextClipB = cy1
        }
        if (nextClipR <= nextClipL || nextClipB <= nextClipT) return true
        val childBaseX = if (n.isScrollable) x0 - n.scrollX else x0
        val childBaseY = if (n.isScrollable) y0 - n.scrollY else y0
        val nextOpaque = parentOpaque && effAlpha >= 0.999f
        for (c in n.children) {
            if (!collectBackdropSubtreeBounds(
                    scene = scene,
                    id = c,
                    baseX = childBaseX,
                    baseY = childBaseY,
                    clipL = nextClipL,
                    clipT = nextClipT,
                    clipR = nextClipR,
                    clipB = nextClipB,
                    parentOpaque = nextOpaque,
                    depth = depth + 1,
                    videoUnderlaysEnabled = videoUnderlaysEnabled,
                    hiddenReorderRowId = hiddenReorderRowId,
                    transformFor = transformFor,
                    outBounds = outBounds,
                    outFlags = outFlags,
                )
            ) {
                return false
            }
        }
        return true
    }

    private fun buildBackdropParentIndex(
        scene: SceneState,
        siblings: IntArray,
        videoUnderlaysEnabled: Boolean,
        hiddenReorderRowId: Int,
        transformFor: (Int) -> GestureController.TransformState?,
    ): BackdropParentIndex {
        val n = siblings.size
        val childPos = HashMap<Int, Int>(n * 2)
        val minX = FloatArray(n)
        val minY = FloatArray(n)
        val maxX = FloatArray(n)
        val maxY = FloatArray(n)
        val hasOpaque = BooleanArray(n)
        val isUnbounded = BooleanArray(n)
        val allList = ArrayList<Int>(n)
        val alwaysList = ArrayList<Int>(4)
        val bucketLists = HashMap<Long, ArrayList<Int>>()
        for (i in 0 until n) {
            val sid = siblings[i]
            childPos[sid] = i
            scratchBounds4[0] = Float.POSITIVE_INFINITY
            scratchBounds4[1] = Float.POSITIVE_INFINITY
            scratchBounds4[2] = Float.NEGATIVE_INFINITY
            scratchBounds4[3] = Float.NEGATIVE_INFINITY
            scratchFlags1[0] = 0
            val bounded = collectBackdropSubtreeBounds(
                scene = scene,
                id = sid,
                baseX = 0f,
                baseY = 0f,
                clipL = Float.NEGATIVE_INFINITY,
                clipT = Float.NEGATIVE_INFINITY,
                clipR = Float.POSITIVE_INFINITY,
                clipB = Float.POSITIVE_INFINITY,
                parentOpaque = true,
                depth = 0,
                videoUnderlaysEnabled = videoUnderlaysEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
                transformFor = transformFor,
                outBounds = scratchBounds4,
                outFlags = scratchFlags1,
            )
            if (!bounded) {
                isUnbounded[i] = true
                hasOpaque[i] = true
                allList.add(i)
                alwaysList.add(i)
            } else if ((scratchFlags1[0] and 1) != 0) {
                val bMinX = scratchBounds4[0]
                val bMinY = scratchBounds4[1]
                val bMaxX = scratchBounds4[2]
                val bMaxY = scratchBounds4[3]
                minX[i] = bMinX
                minY[i] = bMinY
                maxX[i] = bMaxX
                maxY[i] = bMaxY
                hasOpaque[i] = (scratchFlags1[0] and 2) != 0
                allList.add(i)
                val finite = bMinX.isFinite() && bMinY.isFinite() && bMaxX.isFinite() && bMaxY.isFinite()
                val bx0 = if (finite) floor(bMinX / BUCKET_DP).toInt() else 0
                val bx1 = if (finite) floor(bMaxX / BUCKET_DP).toInt() else -1
                val by0 = if (finite) floor(bMinY / BUCKET_DP).toInt() else 0
                val by1 = if (finite) floor(bMaxY / BUCKET_DP).toInt() else -1
                val spanX = bx1.toLong() - bx0.toLong() + 1L
                val spanY = by1.toLong() - by0.toLong() + 1L
                if (finite &&
                    bx1 >= bx0 && by1 >= by0 &&
                    spanX <= MAX_SPAN_BUCKETS.toLong() &&
                    spanY <= MAX_SPAN_BUCKETS.toLong() &&
                    spanX * spanY <= MAX_SPAN_CELLS.toLong()
                ) {
                    for (bx in bx0..bx1) {
                        for (by in by0..by1) {
                            bucketLists.getOrPut(packCell(bx, by)) { ArrayList(4) }.add(i)
                        }
                    }
                } else {
                    alwaysList.add(i)
                }
            }
        }
        val cellBuckets = HashMap<Long, IntArray>(bucketLists.size * 2)
        for ((k, list) in bucketLists) {
            cellBuckets[k] = IntArray(list.size) { list[it] }
        }
        return BackdropParentIndex(
            childPos = childPos,
            allCandidates = IntArray(allList.size) { allList[it] },
            alwaysCheck = IntArray(alwaysList.size) { alwaysList[it] },
            cellBuckets = cellBuckets,
            minX = minX,
            minY = minY,
            maxX = maxX,
            maxY = maxY,
            hasOpaque = hasOpaque,
            isUnbounded = isUnbounded,
        )
    }

    internal fun forEachBackdropCandidate(
        scene: SceneState,
        parentKey: Int,
        siblings: IntArray,
        myChildId: Int,
        earlier: Boolean,
        opaqueOnly: Boolean,
        hasQueryBounds: Boolean,
        qMinX: Float,
        qMinY: Float,
        qMaxX: Float,
        qMaxY: Float,
        videoUnderlaysEnabled: Boolean,
        hiddenReorderRowId: Int,
        transformFor: (Int) -> GestureController.TransformState?,
        onCandidate: (Int) -> Unit,
    ) {
        if (siblings.size <= 1) return
        if (lastBackdropHiddenReorderRowId != hiddenReorderRowId) {
            backdropParents.clear()
            lastBackdropHiddenReorderRowId = hiddenReorderRowId
        }
        val bKey = (parentKey.toLong() shl 1) or (if (videoUnderlaysEnabled) 1L else 0L)
        val idx = backdropParents.getOrPut(bKey) {
            buildBackdropParentIndex(scene, siblings, videoUnderlaysEnabled, hiddenReorderRowId, transformFor)
        }
        val myPos = idx.childPos[myChildId] ?: return
        if (idx.allCandidates.isEmpty()) return
        if (hasQueryBounds && (qMaxX <= qMinX || qMaxY <= qMinY)) return

        val n = siblings.size
        if (backdropStamp.size < n) backdropStamp = IntArray(n)
        backdropStampGen++
        if (backdropStampGen == Int.MAX_VALUE) {
            backdropStamp.fill(0)
            backdropStampGen = 1
        }
        val gen = backdropStampGen
        var matchCount = 0
        fun consider(pos: Int) {
            lastBackdropCandidateAttempts++
            if (earlier) {
                if (pos >= myPos) return
            } else {
                if (pos <= myPos) return
            }
            if (opaqueOnly && !idx.hasOpaque[pos]) return
            if (backdropStamp[pos] == gen) return
            if (hasQueryBounds && !idx.isUnbounded[pos]) {
                if (idx.maxX[pos] <= qMinX || idx.minX[pos] >= qMaxX ||
                    idx.maxY[pos] <= qMinY || idx.minY[pos] >= qMaxY
                ) {
                    return
                }
            }
            backdropStamp[pos] = gen
            if (matchCount == backdropMatched.size) {
                backdropMatched = backdropMatched.copyOf(backdropMatched.size * 2)
            }
            backdropMatched[matchCount++] = pos
        }

        fun scanSorted(arr: IntArray) {
            if (earlier) {
                for (pos in arr) {
                    if (pos >= myPos) break
                    consider(pos)
                }
            } else {
                var k = lowerBound(arr, myPos)
                while (k < arr.size) {
                    consider(arr[k++])
                }
            }
        }

        val finiteQuery = hasQueryBounds &&
            qMinX.isFinite() && qMinY.isFinite() && qMaxX.isFinite() && qMaxY.isFinite()
        if (!finiteQuery) {
            scanSorted(idx.allCandidates)
        } else {
            val bx0 = floor(qMinX / BUCKET_DP).toInt()
            val bx1 = floor(qMaxX / BUCKET_DP).toInt()
            val by0 = floor(qMinY / BUCKET_DP).toInt()
            val by1 = floor(qMaxY / BUCKET_DP).toInt()
            val spanX = bx1.toLong() - bx0.toLong() + 1L
            val spanY = by1.toLong() - by0.toLong() + 1L
            if (bx1 < bx0 || by1 < by0 ||
                spanX > MAX_SPAN_BUCKETS.toLong() ||
                spanY > MAX_SPAN_BUCKETS.toLong() ||
                spanX * spanY > MAX_SPAN_CELLS.toLong()
            ) {
                scanSorted(idx.allCandidates)
            } else {
                scanSorted(idx.alwaysCheck)
                for (bx in bx0..bx1) {
                    for (by in by0..by1) {
                        val arr = idx.cellBuckets[packCell(bx, by)] ?: continue
                        scanSorted(arr)
                    }
                }
            }
        }
        if (matchCount == 0) return
        if (matchCount > 1) {
            for (i in 1 until matchCount) {
                val key = backdropMatched[i]
                var j = i - 1
                while (j >= 0 && backdropMatched[j] > key) {
                    backdropMatched[j + 1] = backdropMatched[j]
                    j--
                }
                backdropMatched[j + 1] = key
            }
        }
        lastBackdropCandidateVisits += matchCount
        for (i in 0 until matchCount) {
            onCandidate(siblings[backdropMatched[i]])
        }
    }

    internal class TraversalAnchorCache {
        private var anchors: Map<Int, NativeViewProjection.TraversalAnchor> = emptyMap()
        private var rev: Long = Long.MIN_VALUE
        private var layoutSeq: Int = Int.MIN_VALUE
        private var axSeq: Long = Long.MIN_VALUE
        private var rootOverride: Int = Int.MIN_VALUE
        private var reorderId: Int = Int.MIN_VALUE
        private var visibleOrder: List<Int> = emptyList()
        private var exposed: Set<Int> = emptySet()

        fun clear() {
            anchors = emptyMap()
            rev = Long.MIN_VALUE
        }

        fun lookup(
            nodeId: Int,
            scene: SceneState,
            exposedNativeOrder: List<Int>,
            canvasExposed: Set<Int>,
            rootOverride: Int,
            reorderId: Int,
            hasGesture: Boolean,
        ): NativeViewProjection.TraversalAnchor {
            if (hasGesture ||
                rev != scene.revision ||
                layoutSeq != scene.nativeViewLayoutSeq ||
                axSeq != scene.axDeltaSeq ||
                this.rootOverride != rootOverride ||
                this.reorderId != reorderId ||
                visibleOrder != exposedNativeOrder ||
                exposed != canvasExposed
            ) {
                anchors = computeNativeViewTraversalNeighbors(
                    scene = scene,
                    visibleNativeIds = exposedNativeOrder.toSet(),
                    exposedCanvasIds = canvasExposed,
                    rootOverride = rootOverride,
                    hiddenReorderRowId = reorderId,
                )
                rev = scene.revision
                layoutSeq = scene.nativeViewLayoutSeq
                axSeq = scene.axDeltaSeq
                this.rootOverride = rootOverride
                this.reorderId = reorderId
                visibleOrder = exposedNativeOrder
                exposed = HashSet(canvasExposed)
            }
            return anchors[nodeId] ?: NativeViewProjection.TraversalAnchor()
        }
    }

    companion object {
        private const val BUCKET_DP = 256f
        private const val MAX_SPAN_BUCKETS = 8
        private const val MAX_SPAN_CELLS = 16
        private fun packCell(bx: Int, by: Int): Long =
            (bx.toLong() shl 32) or (by.toLong() and 0xFFFF_FFFFL)
    }
}

internal fun SceneState.coveredByLaterSibling(
    id: Int,
    l: Float,
    t: Float,
    r: Float,
    b: Float,
    transformFor: (Int) -> GestureController.TransformState? = { null },
    viewHeightDp: Float = 0f,
    rootOverride: Int = 0,
    forAccessibility: Boolean = false,
    strictOpaqueUnrounded: Boolean = false,
    requirePointerOpaque: Boolean = false,
    hiddenReorderRowId: Int = 0,
    cache: OcclusionSyncCache?,
    visitCounter: IntArray? = null,
): Boolean = coveredByLaterSiblingWithScanner(
    id = id,
    l = l,
    t = t,
    r = r,
    b = b,
    transformFor = transformFor,
    viewHeightDp = viewHeightDp,
    rootOverride = rootOverride,
    forAccessibility = forAccessibility,
    strictOpaqueUnrounded = strictOpaqueUnrounded,
    requirePointerOpaque = requirePointerOpaque,
    hiddenReorderRowId = hiddenReorderRowId,
    initialScratchInv = cache?.scratchInv,
    initialScratchPts = cache?.scratchPts,
    visitCounter = visitCounter,
    scanLater = if (cache != null) {
        { parentKey, siblings, childId, parentMatrix, hasActiveModal, onCandidate ->
            cache.forEachLaterCandidate(
                scene = this,
                parentKey = parentKey,
                rootOverride = rootOverride,
                siblings = siblings,
                childId = childId,
                parentMatrix = parentMatrix,
                l = l,
                t = t,
                r = r,
                b = b,
                hasActiveModal = hasActiveModal,
                transformFor = transformFor,
                forAccessibility = forAccessibility,
                strictOpaqueUnrounded = strictOpaqueUnrounded,
                requirePointerOpaque = requirePointerOpaque,
                hiddenReorderRowId = hiddenReorderRowId,
                onCandidate = onCandidate,
            )
        }
    } else {
        null
    },
)
