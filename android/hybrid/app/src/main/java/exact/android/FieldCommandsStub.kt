@file:Suppress("UNUSED_PARAMETER")
package exact.android

import java.nio.ByteBuffer

internal const val FIELD_COMMANDS = false

internal typealias FieldCommandHost = Any
internal const val focusCommand = 0L
internal fun FieldCommandHost.applyFieldCommand(id: Int) {}

internal fun ByteBuffer.blursSurface(surface: Int, top: Int): Boolean = false

internal inline fun ByteBuffer.applyFieldCommands(reveal: (ByteBuffer, Boolean) -> Unit, focus: (Int) -> Unit) {}
