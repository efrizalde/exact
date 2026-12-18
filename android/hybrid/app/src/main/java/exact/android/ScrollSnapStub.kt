@file:Suppress("UNUSED_PARAMETER")
package exact.android

import java.nio.ByteBuffer

internal const val SCROLL_SNAP = false
typealias ScrollSnapHost = ExactPickerHost

internal fun SceneState.clearSnap() {}
internal fun SceneState.removeSnap(id: Int) {}
internal fun SceneState.readSnap(id: Int, geometry: Int, buf: ByteBuffer) {}
internal fun SceneState.snapTarget(node: SceneNode, across: Boolean, projected: Float) = projected
