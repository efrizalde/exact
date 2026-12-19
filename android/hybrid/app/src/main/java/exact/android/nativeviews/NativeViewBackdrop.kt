package exact.android

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Path
import android.graphics.RectF
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

internal class BackdropClipOutScratch {
    private val shapePath = Path()
    private val clipPath = Path()
    private val rect = RectF()
    private val matrix = Matrix()
    private val matrixVals = FloatArray(9)
    private val radiiPx = FloatArray(8)

    fun clipOutAll(
        canvas: Canvas,
        layers: List<NativeViewProjection.BackdropLayer>,
        density: Float,
        wPx: Float,
        hPx: Float,
    ): Int {
        if (layers.isEmpty()) return -1
        val save = canvas.save()
        for (layer in layers) {
            if (layer.fullCoverage) {
                canvas.clipOutRect(0f, 0f, wPx, hPx)
                continue
            }
            val rm = layer.relMatrix
            val lRadii = layer.radiiDp
            val clipRect = layer.clipRectDp
            val hasMatrix = rm != null && rm.size >= 9
            val hasRadii = lRadii != null && lRadii.size == 8
            val hasClip = clipRect != null && clipRect.size >= 4
            if (!hasMatrix && !hasRadii) {
                var l = layer.leftDp * density
                var t = layer.topDp * density
                var r = layer.rightDp * density
                var b = layer.bottomDp * density
                if (hasClip) {
                    l = maxOf(l, clipRect[0] * density)
                    t = maxOf(t, clipRect[1] * density)
                    r = minOf(r, clipRect[2] * density)
                    b = minOf(b, clipRect[3] * density)
                }
                if (r > l && b > t) canvas.clipOutRect(l, t, r, b)
                continue
            }
            shapePath.reset()
            rect.set(layer.leftDp * density, layer.topDp * density, layer.rightDp * density, layer.bottomDp * density)
            if (hasRadii) {
                for (k in 0 until 8) radiiPx[k] = lRadii[k] * density
                shapePath.addRoundRect(rect, radiiPx, Path.Direction.CW)
            } else {
                shapePath.addRect(rect, Path.Direction.CW)
            }
            if (hasMatrix) {
                for (k in 0 until 9) matrixVals[k] = rm[k]
                matrixVals[Matrix.MTRANS_X] *= density
                matrixVals[Matrix.MTRANS_Y] *= density
                matrix.setValues(matrixVals)
                shapePath.transform(matrix)
            }
            if (hasClip) {
                clipPath.reset()
                clipPath.addRect(
                    clipRect[0] * density,
                    clipRect[1] * density,
                    clipRect[2] * density,
                    clipRect[3] * density,
                    Path.Direction.CW,
                )
                shapePath.op(clipPath, Path.Op.INTERSECT)
            }
            canvas.clipOutPath(shapePath)
        }
        return save
    }
}


private fun blendSrcOver(dstArgb: Int, srcArgb: Int): Int {
    val srcA = ((srcArgb ushr 24) and 0xFF) / 255f
    if (srcA <= 0f) return dstArgb
    if (srcA >= 0.999f || (dstArgb ushr 24) == 0) return srcArgb
    val dstA = ((dstArgb ushr 24) and 0xFF) / 255f
    val outA = srcA + dstA * (1f - srcA)
    if (outA <= 1e-6f) return 0
    val srcR = ((srcArgb ushr 16) and 0xFF) / 255f
    val srcG = ((srcArgb ushr 8) and 0xFF) / 255f
    val srcB = (srcArgb and 0xFF) / 255f
    val dstR = ((dstArgb ushr 16) and 0xFF) / 255f
    val dstG = ((dstArgb ushr 8) and 0xFF) / 255f
    val dstB = (dstArgb and 0xFF) / 255f
    val r = (((srcR * srcA + dstR * dstA * (1f - srcA)) / outA) * 255f).roundToInt().coerceIn(0, 255)
    val g = (((srcG * srcA + dstG * dstA * (1f - srcA)) / outA) * 255f).roundToInt().coerceIn(0, 255)
    val b = (((srcB * srcA + dstB * dstA * (1f - srcA)) / outA) * 255f).roundToInt().coerceIn(0, 255)
    val a = (outA * 255f).roundToInt().coerceIn(0, 255)
    return (a shl 24) or (r shl 16) or (g shl 8) or b
}

private fun modulateColorAlpha(argb: Int, alpha: Float): Int {
    if (alpha >= 0.999f) return argb
    val a = (((argb ushr 24) and 0xFF) * alpha).roundToInt().coerceIn(0, 255)
    if (a == 0) return 0
    return (a shl 24) or (argb and 0x00FFFFFF)
}

/**
 * Build an exact ordered nested opacity-group backdrop stack for [nodeId] so arbitrary depths of
 * translucent ancestors each apply their group opacity once, retaining projected ancestor and
 * earlier-sibling solid/rounded/transformed/clipped fills behind translucent native views and
 * recording opaque later-sibling cutouts inside any shared translucent ancestor group so overlapping
 * later opaque siblings never double-blend over the underlay. When [cache] is provided, both
 * earlier-sibling backdrops and later-sibling cutouts share the per-sync spatial bucket index to
 * avoid quadratic scans on large fading sibling lists.
 */
internal fun resolveNativeBackdropPlan(
    scene: SceneState,
    nodeId: Int,
    rootOverride: Int = 0,
    selfAlphaOverride: Float? = null,
    hiddenReorderRowId: Int = 0,
    cache: OcclusionSyncCache? = null,
    isVideoUnderlay: (Int) -> Boolean = { true },
    transformFor: (Int) -> GestureController.TransformState? = { null },
): NativeViewProjection.BackdropPlan {
    val node = scene.nodes[nodeId] ?: return NativeViewProjection.BackdropPlan()
    val gtSelf = transformFor(nodeId)
    val nodeW = node.shownWidth
    val nodeH = gtSelf.heightOr(node.shownHeight)
    val selfAlpha = (selfAlphaOverride ?: (node.opacity * (gtSelf?.opacity ?: 1f))).coerceIn(0f, 1f)
    if (selfAlpha <= 0f || nodeW <= 0f || nodeH <= 0f || (gtSelf != null && gtSelf.scale <= 0f)) {
        return NativeViewProjection.BackdropPlan(containerAlpha = 0f, contentAlpha = 0f)
    }
    val childOpaque = (node.bgColor ushr 24) == 255 && selfAlpha >= 0.999f

    val chain = IntArray(MAX_SCENE_DEPTH)
    val alphas = FloatArray(MAX_SCENE_DEPTH)
    var depth = 0
    var cur = if (rootOverride != 0 && nodeId == rootOverride) 0 else node.parentId
    while (cur != 0 && depth < MAX_SCENE_DEPTH) {
        val anc = scene.nodes[cur] ?: break
        val a = (anc.opacity.coerceIn(0f, 1f) * (transformFor(cur)?.opacity ?: 1f).coerceIn(0f, 1f))
        if (a <= 0f) return NativeViewProjection.BackdropPlan(containerAlpha = 0f, contentAlpha = 0f)
        chain[depth] = cur
        alphas[depth] = a
        depth++
        if (rootOverride != 0 && cur == rootOverride) break
        cur = anc.parentId
    }
    val checkRootSiblings = rootOverride == 0 && scene.roots.size > 1
    if (depth == 0 && (childOpaque || !checkRootSiblings)) {
        return NativeViewProjection.BackdropPlan(containerAlpha = selfAlpha)
    }

    val hasTranslucentBelow = BooleanArray(depth + 1)
    var seenTranslucent = false
    for (i in 0 until depth) {
        hasTranslucentBelow[i] = seenTranslucent
        if (alphas[i] < 0.999f) seenTranslucent = true
    }
    hasTranslucentBelow[depth] = seenTranslucent

    val ancMatrices = arrayOfNulls<NativeAffine2D>(depth)
    val ancHeights = FloatArray(depth)
    val m = NativeAffine2D()
    for (i in depth - 1 downTo 0) {
        val aid = chain[i]
        val p = scene.nodes[aid] ?: continue
        val pgt = transformFor(aid)
        if (pgt != null && pgt.scale <= 0f) {
            return NativeViewProjection.BackdropPlan(containerAlpha = 0f, contentAlpha = 0f)
        }
        val col = scene.columnOf(aid)
        val pH = pgt.heightOr(p.shownHeight)
        ancHeights[i] = pH
        val isOverrideRoot = rootOverride != 0 && aid == rootOverride
        val baseX = if (isOverrideRoot) 0f else p.shownX + scene.transforms.dx(p) + (col?.colX ?: 0f)
        val baseY = if (isOverrideRoot) 0f else p.shownY + scene.transforms.dy(p)
        m.preTranslate(baseX + (pgt?.tx ?: 0f), baseY + (pgt?.ty ?: 0f))
        if (pgt != null && pgt.hasNonIdentity()) {
            if (pgt.rotateDeg != 0f) m.preRotate(pgt.rotateDeg, p.shownWidth * 0.5f, pH * 0.5f)
            if (pgt.scale != 1f) m.preScale(pgt.scale, pgt.scale, p.shownWidth * 0.5f, pH * 0.5f)
        }
        ancMatrices[i] = m.copy()
        if (p.isScrollable) {
            m.preTranslate(-p.scrollX, -p.scrollY)
        }
    }
    val selfCol = scene.columnOf(node.id)
    val selfX = if (rootOverride != 0 && node.id == rootOverride) 0f else node.shownX + scene.transforms.dx(node) + (selfCol?.colX ?: 0f)
    val selfY = if (rootOverride != 0 && node.id == rootOverride) 0f else node.shownY + scene.transforms.dy(node)
    m.preTranslate(selfX + (gtSelf?.tx ?: 0f), selfY + (gtSelf?.ty ?: 0f))
    if (gtSelf != null && gtSelf.hasNonIdentity()) {
        if (gtSelf.rotateDeg != 0f) m.preRotate(gtSelf.rotateDeg, nodeW * 0.5f, nodeH * 0.5f)
        if (gtSelf.scale != 1f) m.preScale(gtSelf.scale, gtSelf.scale, nodeW * 0.5f, nodeH * 0.5f)
    }
    val nodeWorldMat = m
    val invNode = NativeAffine2D()
    val hasInvNode = nodeWorldMat.invertTo(invNode)

    val rawLayers = ArrayList<NativeViewProjection.BackdropLayer>(depth + 4)
    val ancGroupLayerIdx = IntArray(depth) { -1 }
    var currentTranslucentGroupIdx = -1
    val rel = NativeAffine2D()
    val invRel = NativeAffine2D()
    val ancBounds = FloatArray(4)
    val invChildBase = NativeAffine2D()
    val nodeToChildSpace = NativeAffine2D()
    val queryBounds = FloatArray(4)

    fun scanSiblingsAt(
        parentKey: Int,
        siblings: IntArray,
        pathChildId: Int,
        childBase: NativeAffine2D,
        earlier: Boolean,
        opaqueOnly: Boolean,
        out: MutableList<NativeViewProjection.BackdropLayer>,
        canvasOut: MutableList<NativeViewProjection.BackdropLayer>? = null,
    ) {
        if (!hasInvNode || siblings.size <= 1) return
        val myEntry = scene.entryByNode[pathChildId]
        fun visitSibling(sibId: Int) {
            val sibEntry = scene.entryByNode[sibId]
            if (myEntry != null && sibEntry != null &&
                myEntry.modalGroup == 0 && sibEntry.modalGroup == 0 &&
                myEntry.outlet != 0 && myEntry.outlet == sibEntry.outlet &&
                myEntry.column != sibEntry.column
            ) {
                return
            }
            collectSubtreeBackdropShapes(
                scene = scene,
                id = sibId,
                parentMat = childBase,
                invNode = invNode,
                nodeW = nodeW,
                nodeH = nodeH,
                opaqueOnly = opaqueOnly,
                videoUnderlaysEnabled = rootOverride == 0,
                isVideoUnderlay = isVideoUnderlay,
                hiddenReorderRowId = hiddenReorderRowId,
                transformFor = transformFor,
                depth = 0,
                clipped = false,
                clipL = Float.NEGATIVE_INFINITY,
                clipT = Float.NEGATIVE_INFINITY,
                clipR = Float.POSITIVE_INFINITY,
                clipB = Float.POSITIVE_INFINITY,
                out = out,
                canvasOut = canvasOut,
            )
        }
        if (cache != null) {
            val hasBounds = childBase.invertTo(invChildBase)
            if (hasBounds) {
                nodeToChildSpace.setProduct(invChildBase, nodeWorldMat)
                nodeToChildSpace.mapRectBounds(0f, 0f, nodeW, nodeH, queryBounds)
            }
            cache.forEachBackdropCandidate(
                scene = scene,
                parentKey = parentKey,
                siblings = siblings,
                myChildId = pathChildId,
                earlier = earlier,
                opaqueOnly = opaqueOnly,
                hasQueryBounds = hasBounds,
                qMinX = queryBounds[0] - 1e-3f,
                qMinY = queryBounds[1] - 1e-3f,
                qMaxX = queryBounds[2] + 1e-3f,
                qMaxY = queryBounds[3] + 1e-3f,
                videoUnderlaysEnabled = rootOverride == 0,
                hiddenReorderRowId = hiddenReorderRowId,
                transformFor = transformFor,
                onCandidate = ::visitSibling,
            )
        } else {
            var seen = false
            for (sibId in siblings) {
                if (sibId == pathChildId) {
                    if (earlier) break
                    seen = true
                    continue
                }
                if (!earlier && !seen) continue
                visitSibling(sibId)
            }
        }
    }

    if (checkRootSiblings && (!childOpaque || hasTranslucentBelow[depth])) {
        val topId = if (depth > 0) chain[depth - 1] else node.id
        scanSiblingsAt(
            parentKey = 0,
            siblings = scene.roots,
            pathChildId = topId,
            childBase = NativeAffine2D(),
            earlier = true,
            opaqueOnly = false,
            out = rawLayers,
        )
    }

    for (i in depth - 1 downTo 0) {
        val a = alphas[i]
        val anc = scene.nodes[chain[i]]
        var bg = anc?.bgColor ?: 0
        var fullCoverage = true
        var leftDp = 0f
        var topDp = 0f
        var rightDp = 0f
        var bottomDp = 0f
        var radiiDp: FloatArray? = null
        var relMatrix: FloatArray? = null

        if ((bg ushr 24) != 0 && anc != null) {
            val pW = anc.shownWidth
            val pH = ancHeights[i]
            val mAnc = ancMatrices[i]
            if (pW <= 0f || pH <= 0f) {
                bg = 0
            } else if (hasInvNode && mAnc != null) {
                rel.setProduct(invNode, mAnc)
                rel.mapRectBounds(0f, 0f, pW, pH, ancBounds)
                if (ancBounds[2] <= 0f || ancBounds[0] >= nodeW || ancBounds[3] <= 0f || ancBounds[1] >= nodeH) {
                    bg = 0
                } else {
                    val maxR = min(pW, pH) * 0.5f
                    val rTL = anc.radiusTL.coerceIn(0f, maxR)
                    val rTR = anc.radiusTR.coerceIn(0f, maxR)
                    val rBR = anc.radiusBR.coerceIn(0f, maxR)
                    val rBL = anc.radiusBL.coerceIn(0f, maxR)
                    val hasRadius = maxOf(rTL, rTR, rBR, rBL) > 0.01f
                    fullCoverage = if (rel.invertTo(invRel)) {
                        var coversAll = true
                        for (cIdx in 0 until 4) {
                            val cx = if (cIdx == 1 || cIdx == 2) nodeW else 0f
                            val cy = if (cIdx == 2 || cIdx == 3) nodeH else 0f
                            val px = invRel.mapX(cx, cy)
                            val py = invRel.mapY(cx, cy)
                            if (px < -1e-3f || px > pW + 1e-3f || py < -1e-3f || py > pH + 1e-3f ||
                                (hasRadius && pointOutsideClosedRoundedCorners(
                                    px.coerceIn(0f, pW),
                                    py.coerceIn(0f, pH),
                                    pW,
                                    pH,
                                    rTL,
                                    rTR,
                                    rBR,
                                    rBL,
                                ))
                            ) {
                                coversAll = false
                                break
                            }
                        }
                        coversAll
                    } else {
                        false
                    }
                    if (!fullCoverage) {
                        val axisAlignedPos = abs(rel.b) <= 1e-4f && abs(rel.c) <= 1e-4f && rel.a > 0f && rel.d > 0f
                        if (axisAlignedPos) {
                            leftDp = rel.tx
                            topDp = rel.ty
                            rightDp = rel.tx + rel.a * pW
                            bottomDp = rel.ty + rel.d * pH
                            if (hasRadius) {
                                radiiDp = floatArrayOf(
                                    rTL * rel.a, rTL * rel.d,
                                    rTR * rel.a, rTR * rel.d,
                                    rBR * rel.a, rBR * rel.d,
                                    rBL * rel.a, rBL * rel.d,
                                )
                            }
                        } else {
                            leftDp = 0f
                            topDp = 0f
                            rightDp = pW
                            bottomDp = pH
                            if (hasRadius) {
                                radiiDp = floatArrayOf(rTL, rTL, rTR, rTR, rBR, rBR, rBL, rBL)
                            }
                            relMatrix = floatArrayOf(rel.a, rel.c, rel.tx, rel.b, rel.d, rel.ty, 0f, 0f, 1f)
                        }
                    }
                }
            }
        }

        val opensGroup = rawLayers.isEmpty() || a < 0.999f
        if (!opensGroup) {
            ancGroupLayerIdx[i] = currentTranslucentGroupIdx
            if ((bg ushr 24) != 0) {
                val last = rawLayers[rawLayers.size - 1]
                if (fullCoverage && last.fullCoverage && !last.isClear && last.groupChildren.isEmpty()) {
                    rawLayers[rawLayers.size - 1] = NativeViewProjection.BackdropLayer(
                        alpha = last.alpha,
                        color = blendSrcOver(last.color, bg),
                        fullCoverage = true,
                    )
                } else {
                    rawLayers.add(
                        NativeViewProjection.BackdropLayer(
                            alpha = 1f,
                            color = bg,
                            fullCoverage = fullCoverage,
                            leftDp = leftDp,
                            topDp = topDp,
                            rightDp = rightDp,
                            bottomDp = bottomDp,
                            radiiDp = radiiDp,
                            relMatrix = relMatrix,
                        ),
                    )
                }
            }
        } else {
            if (a < 0.999f) currentTranslucentGroupIdx = rawLayers.size
            ancGroupLayerIdx[i] = currentTranslucentGroupIdx
            rawLayers.add(
                NativeViewProjection.BackdropLayer(
                    alpha = a,
                    color = bg,
                    fullCoverage = fullCoverage,
                    leftDp = leftDp,
                    topDp = topDp,
                    rightDp = rightDp,
                    bottomDp = bottomDp,
                    radiiDp = radiiDp,
                    relMatrix = relMatrix,
                ),
            )
        }

        // Preserve earlier-sibling painted backgrounds behind translucent native views (or behind
        // translucent ancestor groups above an opaque native view) in true scene paint order.
        if (anc != null && (!childOpaque || hasTranslucentBelow[i])) {
            val mAnc = ancMatrices[i]
            if (mAnc != null && anc.children.size > 1) {
                val pathChildId = if (i == 0) node.id else chain[i - 1]
                val childBase = mAnc.copy()
                if (anc.isScrollable) childBase.preTranslate(-anc.scrollX, -anc.scrollY)
                scanSiblingsAt(
                    parentKey = anc.id,
                    siblings = anc.children,
                    pathChildId = pathChildId,
                    childBase = childBase,
                    earlier = true,
                    opaqueOnly = false,
                    out = rawLayers,
                )
            }
        }
    }

    // An opaque child completely covers backgrounds painted inside its innermost opacity group.
    if (childOpaque && rawLayers.isNotEmpty()) {
        var idx = rawLayers.size - 1
        while (idx >= 0) {
            val layer = rawLayers[idx]
            val groupStart = layer.alpha < 0.999f && layer.groupChildren.isEmpty()
            if (groupStart) {
                rawLayers[idx] = NativeViewProjection.BackdropLayer(alpha = layer.alpha, color = 0)
                break
            } else {
                rawLayers.removeAt(idx)
            }
            idx--
        }
    }

    // Collect opaque later-sibling cutouts inside any translucent ancestor group so overlapping
    // Canvas siblings inside shared nested opacity groups composite directly on Canvas (skipping
    // the underlay punch) while the native container clears those regions at rootSave.
    var finalCutouts: ArrayList<NativeViewProjection.BackdropLayer>? = null
    var canvasPunchExclusions: ArrayList<NativeViewProjection.BackdropLayer>? = null
    if (currentTranslucentGroupIdx >= 0 && hasInvNode) {
        for (i in depth - 1 downTo 0) {
            if (ancGroupLayerIdx[i] < 0) continue
            val anc = scene.nodes[chain[i]] ?: continue
            val ancMat = ancMatrices[i] ?: continue
            if (anc.children.size <= 1) continue
            val pathChildId = if (i == 0) node.id else chain[i - 1]
            val childBase = ancMat.copy()
            if (anc.isScrollable) childBase.preTranslate(-anc.scrollX, -anc.scrollY)
            val cuts = finalCutouts ?: ArrayList<NativeViewProjection.BackdropLayer>(2)
            val canvasExcl = canvasPunchExclusions ?: ArrayList<NativeViewProjection.BackdropLayer>(2)
            val beforeCuts = cuts.size
            val beforeCanvas = canvasExcl.size
            scanSiblingsAt(
                parentKey = anc.id,
                siblings = anc.children,
                pathChildId = pathChildId,
                childBase = childBase,
                earlier = false,
                opaqueOnly = true,
                out = cuts,
                canvasOut = canvasExcl,
            )
            if (cuts.size > beforeCuts && finalCutouts == null) finalCutouts = cuts
            if (canvasExcl.size > beforeCanvas && canvasPunchExclusions == null) canvasPunchExclusions = canvasExcl
        }
    }

    // Propagate earlier underlay CLEAR cutouts before enclosing translucent groups so lower-Z
    // native views and video surfaces stay uncovered through overlapping transparent containers.
    val finalLayers = propagateClearsInGroup(rawLayers, nodeW, nodeH)
    val outCutouts: List<NativeViewProjection.BackdropLayer> = finalCutouts ?: emptyList()
    val outCanvasExcl: List<NativeViewProjection.BackdropLayer> = canvasPunchExclusions ?: emptyList()

    // Fold leading transparent layers (without sibling groups) into containerAlpha,
    // and drop leading CLEAR cutouts that have no preceding painted backdrop to clear.
    var start = 0
    var containerAlpha = 1f
    while (start < finalLayers.size) {
        val cur = finalLayers[start]
        if ((cur.color ushr 24) == 0 && cur.groupChildren.isEmpty()) {
            if (!cur.isClear) containerAlpha *= cur.alpha
            start++
        } else {
            break
        }
    }
    if (start >= finalLayers.size) {
        return NativeViewProjection.BackdropPlan(
            containerAlpha = (containerAlpha * selfAlpha).coerceIn(0f, 1f),
            needsRootSaveLayer = outCutouts.isNotEmpty(),
            finalCutouts = outCutouts,
            canvasPunchExclusions = outCanvasExcl,
        )
    }
    // Fold the outermost remaining layer's alpha into containerAlpha unless it is a sibling group
    // or a clear cutout.
    val first = finalLayers[start]
    val firstAlpha: Float
    if (first.groupChildren.isEmpty() && !first.isClear) {
        containerAlpha *= first.alpha
        firstAlpha = 1f
    } else {
        firstAlpha = first.alpha
    }
    var hasAnyClear = false
    for (k in start until finalLayers.size) {
        if (layerHasClear(finalLayers[k])) {
            hasAnyClear = true
            break
        }
    }
    val needsRootSaveLayer = outCutouts.isNotEmpty() ||
        (hasAnyClear && (firstAlpha >= 0.999f || first.groupChildren.isNotEmpty()))
    val out = ArrayList<NativeViewProjection.BackdropLayer>(finalLayers.size - start)
    out.add(
        NativeViewProjection.BackdropLayer(
            alpha = firstAlpha,
            color = first.color,
            fullCoverage = first.fullCoverage,
            leftDp = first.leftDp,
            topDp = first.topDp,
            rightDp = first.rightDp,
            bottomDp = first.bottomDp,
            radiiDp = first.radiiDp,
            relMatrix = first.relMatrix,
            clipRectDp = first.clipRectDp,
            isClear = first.isClear,
            groupChildren = first.groupChildren,
            clipOut = first.clipOut,
        ),
    )
    for (k in start + 1 until finalLayers.size) {
        out.add(finalLayers[k])
    }
    return NativeViewProjection.BackdropPlan(
        layers = out,
        containerAlpha = containerAlpha.coerceIn(0f, 1f),
        contentAlpha = selfAlpha,
        needsRootSaveLayer = needsRootSaveLayer,
        finalCutouts = outCutouts,
        canvasPunchExclusions = outCanvasExcl,
    )
}

internal fun layerHasClear(layer: NativeViewProjection.BackdropLayer): Boolean =
    layer.isClear || layer.groupChildren.any(::layerHasClear)

private fun isOpaqueBackdropLayer(layer: NativeViewProjection.BackdropLayer): Boolean =
    !layer.isClear && layer.groupChildren.isEmpty() && layer.alpha >= 0.999f && (layer.color ushr 24) == 255

private fun layerEffectiveBounds(layer: NativeViewProjection.BackdropLayer, nodeW: Float, nodeH: Float, out: FloatArray) {
    val clip = layer.clipRectDp
    val hasClip = clip != null && clip.size >= 4
    out[0] = if (layer.fullCoverage) 0f else if (hasClip) max(layer.leftDp, clip[0]) else layer.leftDp
    out[1] = if (layer.fullCoverage) 0f else if (hasClip) max(layer.topDp, clip[1]) else layer.topDp
    out[2] = if (layer.fullCoverage) nodeW else if (hasClip) min(layer.rightDp, clip[2]) else layer.rightDp
    out[3] = if (layer.fullCoverage) nodeH else if (hasClip) min(layer.bottomDp, clip[3]) else layer.bottomDp
}

private fun opaqueLayerCoversClear(
    opaque: NativeViewProjection.BackdropLayer,
    clear: NativeViewProjection.BackdropLayer,
    nodeW: Float,
    nodeH: Float,
): Boolean {
    if (opaque.fullCoverage) return true
    if (opaque.radiiDp != null || opaque.relMatrix != null) return false
    val ob = FloatArray(4)
    layerEffectiveBounds(opaque, nodeW, nodeH, ob)
    if (ob[2] <= ob[0] || ob[3] <= ob[1]) return false
    if (clear.relMatrix != null) {
        return ob[0] <= 1e-3f && ob[1] <= 1e-3f && ob[2] >= nodeW - 1e-3f && ob[3] >= nodeH - 1e-3f
    }
    val cb = FloatArray(4)
    layerEffectiveBounds(clear, nodeW, nodeH, cb)
    return ob[0] <= cb[0] + 1e-3f && ob[1] <= cb[1] + 1e-3f && ob[2] >= cb[2] - 1e-3f && ob[3] >= cb[3] - 1e-3f
}

private fun backdropLayersOverlap(
    a: NativeViewProjection.BackdropLayer,
    b: NativeViewProjection.BackdropLayer,
    nodeW: Float,
    nodeH: Float,
): Boolean {
    if (a.fullCoverage || b.fullCoverage || a.relMatrix != null || b.relMatrix != null) return true
    val ab = FloatArray(4)
    val bb = FloatArray(4)
    layerEffectiveBounds(a, nodeW, nodeH, ab)
    layerEffectiveBounds(b, nodeW, nodeH, bb)
    return ab[2] > bb[0] && ab[0] < bb[2] && ab[3] > bb[1] && ab[1] < bb[3]
}

private fun hoistClearsFromSlice(
    layers: List<NativeViewProjection.BackdropLayer>,
    fromIndex: Int,
    nodeW: Float,
    nodeH: Float,
    out: MutableList<NativeViewProjection.BackdropLayer>,
) {
    for (j in fromIndex until layers.size) {
        val cur = layers[j]
        val localClears = when {
            cur.isClear -> listOf(cur)
            cur.groupChildren.isNotEmpty() -> ArrayList<NativeViewProjection.BackdropLayer>(2).also {
                hoistClearsFromSlice(cur.groupChildren, 0, nodeW, nodeH, it)
            }
            else -> emptyList()
        }
        for (c in localClears) {
            var fullyCovered = false
            var extraClips: ArrayList<NativeViewProjection.BackdropLayer>? = null
            for (p in j + 1 until layers.size) {
                val later = layers[p]
                if (!later.isClear && later.groupChildren.isEmpty() && later.alpha < 0.999f) break
                if (!isOpaqueBackdropLayer(later)) continue
                if (opaqueLayerCoversClear(later, c, nodeW, nodeH)) {
                    fullyCovered = true
                    break
                }
                if (backdropLayersOverlap(later, c, nodeW, nodeH)) {
                    if (extraClips == null) extraClips = ArrayList(2)
                    extraClips.add(later)
                }
            }
            if (!fullyCovered) out.add(if (extraClips == null) c else c.withClipOut(extraClips))
        }
    }
}

internal fun propagateClearsInGroup(
    layers: List<NativeViewProjection.BackdropLayer>,
    nodeW: Float,
    nodeH: Float,
): List<NativeViewProjection.BackdropLayer> {
    if (layers.none(::layerHasClear)) return layers
    val res = ArrayList<NativeViewProjection.BackdropLayer>(layers.size + 2)
    for (k in layers.indices) {
        val l = layers[k]
        if (l.groupChildren.isNotEmpty()) {
            val sub = propagateClearsInGroup(l.groupChildren, nodeW, nodeH)
            hoistClearsFromSlice(l.groupChildren, 0, nodeW, nodeH, res)
            res.add(NativeViewProjection.BackdropLayer(alpha = l.alpha, groupChildren = sub))
        } else {
            if (l.alpha < 0.999f) hoistClearsFromSlice(layers, k + 1, nodeW, nodeH, res)
            res.add(l)
        }
    }
    return res
}

private fun collectSubtreeBackdropShapes(
    scene: SceneState,
    id: Int,
    parentMat: NativeAffine2D,
    invNode: NativeAffine2D,
    nodeW: Float,
    nodeH: Float,
    opaqueOnly: Boolean,
    videoUnderlaysEnabled: Boolean,
    isVideoUnderlay: (Int) -> Boolean,
    hiddenReorderRowId: Int,
    transformFor: (Int) -> GestureController.TransformState?,
    depth: Int,
    clipped: Boolean,
    clipL: Float,
    clipT: Float,
    clipR: Float,
    clipB: Float,
    out: MutableList<NativeViewProjection.BackdropLayer>,
    canvasOut: MutableList<NativeViewProjection.BackdropLayer>? = null,
) {
    if (depth >= MAX_SCENE_DEPTH || (hiddenReorderRowId != 0 && id == hiddenReorderRowId)) return
    val n = scene.nodes[id] ?: return
    val gt = transformFor(id)
    if (gt != null && gt.scale <= 0f) return
    val selfAlpha = n.opacity.coerceIn(0f, 1f) * (gt?.opacity ?: 1f).coerceIn(0f, 1f)
    val effH = gt.heightOr(n.shownHeight)
    if (n.isCovered || n.isDialogRoot) return
    if (opaqueOnly) {
        if (selfAlpha < 0.999f) return
    } else if (selfAlpha <= 0f) {
        return
    }
    val isolateGroup = !opaqueOnly && selfAlpha < 0.999f
    val target = if (isolateGroup) ArrayList<NativeViewProjection.BackdropLayer>(4) else out
    val col = scene.columnOf(id)
    val mBox = parentMat.copy()
    mBox.preTranslate(
        n.shownX + scene.transforms.dx(n) + (col?.colX ?: 0f) + (gt?.tx ?: 0f),
        n.shownY + scene.transforms.dy(n) + (gt?.ty ?: 0f),
    )
    if (gt != null && gt.hasNonIdentity()) {
        if (gt.rotateDeg != 0f) mBox.preRotate(gt.rotateDeg, n.shownWidth * 0.5f, effH * 0.5f)
        if (gt.scale != 1f) mBox.preScale(gt.scale, gt.scale, n.shownWidth * 0.5f, effH * 0.5f)
    }
    val rel = NativeAffine2D()
    rel.setProduct(invNode, mBox)
    val axisAlignedPos = abs(rel.b) <= 1e-4f && abs(rel.c) <= 1e-4f && rel.a > 0f && rel.d > 0f
    val bgAlpha = n.bgColor ushr 24
    val isVideoSurface = videoUnderlaysEnabled && n.kind == KIND_VIDEO
    val isLiveVideo = isVideoSurface && isVideoUnderlay(id)
    val emitClear = !opaqueOnly && (n.kind == KIND_NATIVE_VIEW || isLiveVideo)
    val emitsFill = if (opaqueOnly) {
        !isVideoSurface && scene.hasOpaqueBackground(n, 255)
    } else {
        n.kind != KIND_NATIVE_VIEW && !isVideoSurface && bgAlpha != 0
    }
    if ((emitClear || emitsFill) && n.shownWidth > 0f && effH > 0f) {
        val b = FloatArray(4)
        rel.mapRectBounds(0f, 0f, n.shownWidth, effH, b)
        val effL = if (clipped) max(b[0], clipL) else b[0]
        val effT = if (clipped) max(b[1], clipT) else b[1]
        val effR = if (clipped) min(b[2], clipR) else b[2]
        val effB = if (clipped) min(b[3], clipB) else b[3]
        if (effR > effL && effB > effT && effR > 0f && effL < nodeW && effB > 0f && effT < nodeH) {
            val maxR = min(n.shownWidth, effH) * 0.5f
            val rTL = n.radiusTL.coerceIn(0f, maxR)
            val rTR = n.radiusTR.coerceIn(0f, maxR)
            val rBR = n.radiusBR.coerceIn(0f, maxR)
            val rBL = n.radiusBL.coerceIn(0f, maxR)
            val hasRadius = maxOf(rTL, rTR, rBR, rBL) > 0.01f
            val emitColor = if (opaqueOnly || emitClear) 0 else n.bgColor
            val emitted = if (axisAlignedPos) {
                val rawL = rel.tx
                val rawT = rel.ty
                val rawR = rel.tx + rel.a * n.shownWidth
                val rawB = rel.ty + rel.d * effH
                val edgeClipped = clipped &&
                    (effL > rawL + 1e-3f || effT > rawT + 1e-3f || effR < rawR - 1e-3f || effB < rawB - 1e-3f)
                if (hasRadius) {
                    NativeViewProjection.BackdropLayer(
                        alpha = 1f,
                        color = emitColor,
                        fullCoverage = false,
                        leftDp = rawL,
                        topDp = rawT,
                        rightDp = rawR,
                        bottomDp = rawB,
                        radiiDp = floatArrayOf(
                            rTL * rel.a, rTL * rel.d,
                            rTR * rel.a, rTR * rel.d,
                            rBR * rel.a, rBR * rel.d,
                            rBL * rel.a, rBL * rel.d,
                        ),
                        clipRectDp = if (edgeClipped) floatArrayOf(clipL, clipT, clipR, clipB) else null,
                        isClear = emitClear,
                    )
                } else {
                    NativeViewProjection.BackdropLayer(
                        alpha = 1f,
                        color = emitColor,
                        fullCoverage = false,
                        leftDp = effL,
                        topDp = effT,
                        rightDp = effR,
                        bottomDp = effB,
                        isClear = emitClear,
                    )
                }
            } else {
                NativeViewProjection.BackdropLayer(
                    alpha = 1f,
                    color = emitColor,
                    fullCoverage = false,
                    leftDp = 0f,
                    topDp = 0f,
                    rightDp = n.shownWidth,
                    bottomDp = effH,
                    radiiDp = if (hasRadius) floatArrayOf(rTL, rTL, rTR, rTR, rBR, rBR, rBL, rBL) else null,
                    relMatrix = floatArrayOf(rel.a, rel.c, rel.tx, rel.b, rel.d, rel.ty, 0f, 0f, 1f),
                    clipRectDp = if (clipped) floatArrayOf(clipL, clipT, clipR, clipB) else null,
                    isClear = emitClear,
                )
            }
            target.add(emitted)
            if (opaqueOnly && n.kind != KIND_NATIVE_VIEW) canvasOut?.add(emitted)
        }
    }
    if (depth + 1 < MAX_SCENE_DEPTH && n.children.isNotEmpty()) {
        var nextClipped = clipped
        var ncl = clipL
        var nct = clipT
        var ncr = clipR
        var ncb = clipB
        var canDescend = true
        if (n.isScrollable || n.clipEnabled) {
            if (!axisAlignedPos) {
                canDescend = false
            } else {
                val cl = if (n.isScrollable) 0f else n.clipX
                val ct = if (n.isScrollable) 0f else n.clipY
                val cr = if (n.isScrollable) n.shownWidth else n.clipX + n.clipW
                val cb = if (n.isScrollable) effH else n.clipY + n.clipH
                ncl = max(ncl, rel.tx + rel.a * cl)
                nct = max(nct, rel.ty + rel.d * ct)
                ncr = min(ncr, rel.tx + rel.a * cr)
                ncb = min(ncb, rel.ty + rel.d * cb)
                if (ncr <= ncl || ncb <= nct) canDescend = false else nextClipped = true
            }
        }
        if (canDescend) {
            if (n.isScrollable) mBox.preTranslate(-n.scrollX, -n.scrollY)
            for (cid in n.children) {
                collectSubtreeBackdropShapes(
                    scene = scene,
                    id = cid,
                    parentMat = mBox,
                    invNode = invNode,
                    nodeW = nodeW,
                    nodeH = nodeH,
                    opaqueOnly = opaqueOnly,
                    videoUnderlaysEnabled = videoUnderlaysEnabled,
                    isVideoUnderlay = isVideoUnderlay,
                    hiddenReorderRowId = hiddenReorderRowId,
                    transformFor = transformFor,
                    depth = depth + 1,
                    clipped = nextClipped,
                    clipL = ncl,
                    clipT = nct,
                    clipR = ncr,
                    clipB = ncb,
                    out = target,
                    canvasOut = canvasOut,
                )
            }
        }
    }
    if (isolateGroup && target.isNotEmpty()) {
        if (target.all { it.isClear }) {
            out.addAll(target)
        } else if (target.size == 1 &&
            !target[0].isClear &&
            target[0].groupChildren.isEmpty()
        ) {
            val only = target[0]
            val modColor = modulateColorAlpha(only.color, selfAlpha)
            if ((modColor ushr 24) != 0) {
                out.add(
                    NativeViewProjection.BackdropLayer(
                        alpha = 1f,
                        color = modColor,
                        fullCoverage = only.fullCoverage,
                        leftDp = only.leftDp,
                        topDp = only.topDp,
                        rightDp = only.rightDp,
                        bottomDp = only.bottomDp,
                        radiiDp = only.radiiDp,
                        relMatrix = only.relMatrix,
                        clipRectDp = only.clipRectDp,
                    ),
                )
            }
        } else {
            out.add(NativeViewProjection.BackdropLayer(alpha = selfAlpha, groupChildren = target))
        }
    }
}

internal fun resolveNativeBackdropColor(
    scene: SceneState,
    nodeId: Int,
    rootOverride: Int = 0,
    effectiveAlpha: Float = scene.nodes[nodeId]?.opacity ?: 1f,
    transformFor: (Int) -> GestureController.TransformState? = { null },
): Int {
    val plan = resolveNativeBackdropPlan(
        scene = scene,
        nodeId = nodeId,
        rootOverride = rootOverride,
        selfAlphaOverride = effectiveAlpha,
        transformFor = transformFor,
    )
    return if (plan.layerColors.isNotEmpty()) plan.layerColors[0] else 0
}
