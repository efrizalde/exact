package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

// Validate the entire batch before changing focus or moving a viewport.
internal fun readSceneCommands(buf: ByteBuffer): ByteBuffer? {
    if (buf.remaining() < 4 || buf.getInt(buf.position()) != 0x45585256) return null
    check(buf.remaining() >= 8) { "truncated EXRV header" }
    buf.int
    val count = buf.int
    check(count in 1..buf.remaining() / 24) { "invalid EXRV count" }
    val rows = buf.slice().order(ByteOrder.LITTLE_ENDIAN)
    rows.limit(count * 24)
    repeat(count) {
        val id = buf.int
        when (val kind = buf.int) {
            0 -> {
                check(LIST_REVEALS)
                buf.position(buf.position() + 16)
            }
            1 -> check(LIST_REVEALS && buf.int in 0..3 && buf.int in 0..3 && buf.int in 0..1 && buf.int == 0)
            2 -> check(LIST_REVEALS && buf.float.isFinite() && buf.long == 0L && buf.int == 0)
            3, 4 -> check(FIELD_COMMANDS && (if (kind == 3) id != 0 else id == 0) &&
                buf.long == 0L && buf.long == 0L)
            else -> error("unknown EXRV command")
        }
    }
    return rows
}
