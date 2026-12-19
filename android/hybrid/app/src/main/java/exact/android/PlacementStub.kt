@file:Suppress("UNUSED_PARAMETER")
package exact.android

import java.nio.ByteBuffer

internal const val LIST_PLACEMENT = false
typealias PlacementOwner = ScrollSnapHost
internal val SceneState.placements get() = PlacementStub
internal object PlacementStub {
    fun read(scene: SceneState, buf: ByteBuffer, renewed: IntArray) {}
    fun resetOnDecodeFailure() {}
    fun owns(node: SceneNode) = false
    fun commit(scene: SceneState) {}
    fun begin(scene: SceneState, id: Int, gesture: Any) {}
    fun rest(scene: SceneState, id: Int, gesture: Any?) {}
    fun move(scene: SceneState, node: SceneNode, force: Boolean) = false
    fun send(h: Long, now: Long) {}
    val live get() = false
    val sequence: Int? get() = null
    fun delivered(scene: SceneState, report: PlacementStub) {}
    fun attach(deliver: (PlacementStub) -> Unit, invalidate: (SceneNode) -> Unit) {}
}
internal object PlacementNative {
    fun scale(h: Long, density: Float) {}
}
