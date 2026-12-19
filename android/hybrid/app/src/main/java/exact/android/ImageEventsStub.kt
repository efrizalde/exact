@file:Suppress("UNUSED_PARAMETER")

package exact.android

import exact.android.images.ImageDemandSpec
import exact.android.images.ImageStore

internal const val IMAGE_EVENTS = false

internal fun ImageDemandSpec.captureImageNode(id: Int) {}

internal fun ImageStore.bindImageEvents(
    scene: SceneState,
    owner: OwnerGate,
    handle: () -> Long,
    nowMs: () -> Long,
    drain: (() -> Unit) -> Unit,
) {}
