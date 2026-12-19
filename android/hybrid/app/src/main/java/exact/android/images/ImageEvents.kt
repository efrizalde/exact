package exact.android

import exact.android.images.ImageDemandSpec
import exact.android.images.ImageResults
import exact.android.images.ImageStore

internal const val IMAGE_EVENTS = true

internal fun ImageDemandSpec.captureImageNode(id: Int) {
    nodeId = id
}

internal fun ImageStore.bindImageEvents(
    scene: SceneState,
    owner: OwnerGate,
    handle: () -> Long,
    nowMs: () -> Long,
    drain: (() -> Unit) -> Unit,
) {
    results = ImageResults(scene) { rev, node, gen, kind, settled ->
        owner.post {
            val h = handle()
            if (h == 0L) return@post
            val busy = Native.hasPendingRevision(h)
            if (!busy) Native.nativeEvent(h, rev, node, gen, kind, "", nowMs())
            drain { settled(busy) }
        }
    }
}
