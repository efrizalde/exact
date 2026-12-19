package exact.android

import exact.android.images.ImageDemandSpec
import exact.android.images.ImageStore
import kotlin.math.ceil

/**
 * Computes live image demand specs from [SceneState], assigning HIGH priority to nodes intersecting
 * the visible viewport (plus 40 dp edge margin) and NORMAL priority to mounted lookahead rows
 * (`LLP 1240.003` D2/S3). Skips covered and closed/hidden dialog subtrees.
 */
internal fun syncSceneImageDemands(
    scene: SceneState,
    images: ImageStore,
    density: Float,
    vpW: Float,
    vpH: Float,
    isDialogOpen: (Int) -> Boolean = { false },
) {
    if (scene.imageNodesByUrl.isEmpty()) {
        images.syncSceneNodes(emptyList())
        return
    }
    val specs = ArrayList<ImageDemandSpec>(scene.imageNodesByUrl.size)
    for ((url, ids) in scene.imageNodesByUrl) {
        if (url.isEmpty() || (!IMAGE_EVENTS && url.startsWith("exact-vec:"))) continue
        for (id in ids) {
            val n = scene.nodes[id] ?: continue
            if (n.isCovered || (n.isDialogRoot && !isDialogOpen(id))) continue
            if (!IMAGE_EVENTS && (n.width <= 0f || n.height <= 0f)) continue
            var absX = if (n.isDialogRoot) 0f else n.x + (scene.columnOf(id)?.colX ?: 0f)
            var absY = if (n.isDialogRoot) 0f else n.y
            var hidden = false
            var openDialogId = if (n.isDialogRoot && isDialogOpen(id)) id else 0
            var pid = if (n.isDialogRoot) 0 else n.parentId
            var depth = 0
            while (pid != 0 && depth < MAX_SCENE_DEPTH) {
                val p = scene.nodes[pid]
                // A load handler can reveal a parent whose opacity starts at zero.
                if (p == null || p.isCovered || (!IMAGE_EVENTS && p.opacity <= 0f)) {
                    hidden = true
                    break
                }
                if (p.isDialogRoot) {
                    if (!isDialogOpen(pid)) {
                        hidden = true
                        break
                    }
                    if (p.isScrollable) {
                        absX -= p.scrollX
                        absY -= p.scrollY
                    }
                    openDialogId = pid
                    break
                }
                absX += p.x + (scene.columnOf(pid)?.colX ?: 0f) - if (p.isScrollable) p.scrollX else 0f
                absY += p.y - if (p.isScrollable) p.scrollY else 0f
                pid = p.parentId
                depth++
            }
            if (hidden) continue
            val boundW: Float
            val boundH: Float
            if (openDialogId != 0) {
                val dlg = scene.nodes[openDialogId]
                boundW = if (dlg != null && dlg.width > 0f) minOf(dlg.width, vpW) else vpW
                boundH = if (dlg != null && dlg.height > 0f) minOf(dlg.height, vpH) else vpH
            } else {
                boundW = vpW
                boundH = vpH
            }
            val visible = absX + n.width >= -40f && absX <= boundW + 40f &&
                absY + n.height >= -40f && absY <= boundH + 40f
            specs.add(
                ImageDemandSpec(
                    url = url,
                    widthPx = ceil(n.width * density).toInt(),
                    heightPx = ceil(n.height * density).toInt(),
                    fit = n.objectFit,
                    priority = if (visible) HTTP_PRIORITY_HIGH else HTTP_PRIORITY_NORMAL,
                ),
            )
            if (IMAGE_EVENTS) specs.last().captureImageNode(id)
        }
    }
    images.syncSceneNodes(specs)
}
