package exact.android.images

import java.io.File
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.Path
import java.nio.file.StandardOpenOption
import java.nio.file.attribute.BasicFileAttributes
import java.util.concurrent.ConcurrentHashMap

/**
 * The app's own files an `image` can preview (LLP 1069.002 D7), named as on Apple:
 * `app:/data/<p>` under [data] (kept), `app:/cache/<p>` under [cache] (refetchable) and
 * `app:/tmp/<p>` under [tmp] (scratch). [forApp] places them in the app's private storage.
 *
 * A name is literal path components: no `%`, backslash or NUL, and no empty, `.` or `..`
 * component. Each component below the root is read without following a link, so a link
 * anywhere below the root is refused, as `O_NOFOLLOW_ANY` refuses it on Apple.
 *
 * The checks and the open are separate steps. A directory swapped for a link after the walk
 * is followed, and a regular file swapped for a FIFO blocks the reading thread, because the
 * open refuses a link only in the last component and does not ask for `O_NONBLOCK`. Only this
 * app writes under its roots, so only the app itself can make either swap.
 */
internal class AppFiles(private val data: File, private val cache: File, private val tmp: File) {
    /** The bytes of the regular file [url] names, or null when it is refused, missing or not 1..[limit] bytes. */
    fun read(url: String, limit: Int): ByteArray? {
        val parts = url.split('/')
        if (parts.size < 3 || parts[0] != "app:") return null
        if (url.any { it == '\u0000' || it == '\\' || it == '%' }) return null
        val names = parts.subList(2, parts.size)
        if (names.any { it.isEmpty() || it == "." || it == ".." }) return null
        val root = when (parts[1]) {
            "data" -> data
            "cache" -> cache
            "tmp" -> tmp
            else -> return null
        }
        return try {
            // A link above the root belongs to the system, so the walk starts at the root's real path.
            var path: Path = root.toPath().toRealPath()
            for ((index, name) in names.withIndex()) {
                path = path.resolve(name)
                val attributes =
                    Files.readAttributes(path, BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)
                val expected = if (index == names.size - 1) attributes.isRegularFile else attributes.isDirectory
                if (!expected) return null
            }
            FileChannel.open(path, StandardOpenOption.READ, LinkOption.NOFOLLOW_LINKS).use { channel ->
                val size = channel.size()
                if (size <= 0 || size > limit) return null
                val buffer = ByteBuffer.allocate(size.toInt())
                while (buffer.hasRemaining() && channel.read(buffer) >= 0) Unit
                if (buffer.hasRemaining()) null else buffer.array()
            }
        } catch (_: Exception) {
            null
        }
    }

    companion object {
        fun forApp(filesDir: File, cacheDir: File) =
            AppFiles(File(filesDir, "data"), File(cacheDir, "cache"), File(cacheDir, "tmp"))
    }
}

/**
 * Decodes of the app's own files, held while the scene shows them. The app may write or
 * replace a file after its image mounts, so, as on Apple, no decode outlives the images that
 * show it, and a miss is read again once the scene's images are next counted.
 */
internal class AppImages<K : Any, B : Any>(private val files: AppFiles, private val urlOf: (K) -> String) {
    private val held = ConcurrentHashMap<K, B>()
    private val missed = ConcurrentHashMap.newKeySet<K>()

    operator fun get(key: K): B? = held[key]

    /** True unless [key] is held or was missed since the last [sync]. */
    fun wanted(key: K): Boolean = !held.containsKey(key) && !missed.contains(key)

    /** Reads [key]'s file of 1..[limit] bytes and holds its decode; false on a miss. */
    fun load(key: K, limit: Int, current: () -> Boolean, decode: (ByteArray) -> B?): Boolean {
        val image = files.read(urlOf(key), limit)?.let(decode)
        // A retired worker cannot repopulate the cache after sync has dropped its URL.
        synchronized(this) {
            if (!current()) return false
            if (image == null) {
                missed.add(key)
                return false
            }
            held[key] = image
            return true
        }
    }

    /** Drops the decodes of files that no image in [shown] names, and forgets every miss. */
    @Synchronized
    fun sync(shown: Set<String>) {
        held.keys.retainAll { urlOf(it) in shown }
        missed.clear()
    }
}
