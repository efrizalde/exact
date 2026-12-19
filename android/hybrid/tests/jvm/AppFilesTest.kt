package exact.android.images

import java.io.File
import java.nio.file.Files

/**
 * Reads `app:/` names and loads their images against a temporary app whose storage directory
 * is reached through a link, as `/data/user/0` reaches `/data/data`. `main` runs every case
 * against [AppFiles] and [AppImages], then against each seeded copy named in its arguments,
 * which the runner compiled into a package of that name and which must each fail a case.
 */
object AppFilesTest {
    /** The `AppFiles.kt` compiled into [pkg], reading the storage at [files] and [caches]. */
    private class Copy(private val pkg: String, files: File, caches: File) {
        private val appFiles: Any = Class.forName("$pkg.AppFiles").getField("Companion").get(null).let {
            it.javaClass.getMethod("forApp", File::class.java, File::class.java).invoke(it, files, caches)
        }

        fun read(url: String, limit: Int) = call(appFiles, "read", url, limit) as ByteArray?

        /** A fresh image holder keyed by URL, whose decode is the file's first byte. */
        fun images(): Any {
            val urlOf = { url: String -> url }
            return Class.forName("$pkg.AppImages").constructors.single().newInstance(appFiles, urlOf)
        }
    }

    private fun call(target: Any, name: String, vararg args: Any?): Any? =
        target.javaClass.methods.single { it.name == name }.invoke(target, *args)

    private fun failures(pkg: String): List<String> {
        val top = Files.createTempDirectory("exact-app-files").toFile()
        try {
            val real = File(top, "real").apply { mkdirs() }
            val alias = File(top, "alias")
            Files.createSymbolicLink(alias.toPath(), real.toPath())
            val data = File(alias, "files/data")
            val cache = File(alias, "cache/cache")
            val tmp = File(alias, "cache/tmp")
            for (dir in listOf(data, cache, tmp, File(data, "sub"), File(top, "outside"))) dir.mkdirs()
            File(data, "a.png").writeBytes(byteArrayOf(1))
            File(data, "sub/b.png").writeBytes(byteArrayOf(2))
            File(data, "sub\\b.png").writeBytes(byteArrayOf(2))
            File(cache, "c.png").writeBytes(byteArrayOf(3))
            File(tmp, "d.png").writeBytes(byteArrayOf(4))
            File(data, "a%20b.png").writeBytes(byteArrayOf(5))
            File(data, "empty.png").writeBytes(ByteArray(0))
            File(data, "big.png").writeBytes(ByteArray(9))
            File(top, "secret.png").writeBytes(byteArrayOf(6))
            File(top, "outside/x.png").writeBytes(byteArrayOf(7))
            Files.createSymbolicLink(File(data, "alias.png").toPath(), File(data, "a.png").toPath())
            Files.createSymbolicLink(File(data, "out.png").toPath(), File(top, "secret.png").toPath())
            Files.createSymbolicLink(File(data, "linked").toPath(), File(top, "outside").toPath())
            Files.createSymbolicLink(File(data, "inner").toPath(), File(data, "sub").toPath())

            val copy = Copy(pkg, File(alias, "files"), File(alias, "cache"))
            val shown = mapOf(
                "app:/data/a.png" to 1, "app:/data/sub/b.png" to 2,
                "app:/cache/c.png" to 3, "app:/tmp/d.png" to 4,
            )
            // Java's file API refuses a NUL itself, so no seed removes the check for one.
            val refused = listOf(
                "app:/", "app:/data", "app:/data/", "app://data/a.png", "app:/unknown/a.png",
                "app:/../secret.png", "app:/data/../../../secret.png", "app:/data/sub/../a.png",
                "app:/data/%2e%2e/a.png", "app:/data/a%20b.png", "app:/data/sub/..", "app:/data/./a.png",
                "app:/data//a.png", "app:/data/sub\\b.png", "app:/data/a.png\u0000", "app:/data/sub",
                "app:/data/missing.png", "app:/data/empty.png", "app:/data/big.png", "app:/data/alias.png",
                "app:/data/out.png", "app:/data/linked/x.png", "app:/data/inner/b.png", "app:/files/data/a.png",
                "/data/a.png", "data/a.png",
            )
            val out = ArrayList<String>()
            for ((url, byte) in shown) {
                val bytes = copy.read(url, 8)
                if (bytes == null || !bytes.contentEquals(byteArrayOf(byte.toByte()))) out.add("not shown: $url")
            }
            for (url in refused) {
                if (copy.read(url, 8) != null) out.add("not refused: $url")
            }

            val images = copy.images()
            val load = { url: String -> call(images, "load", url, 8, { true }, { bytes: ByteArray -> bytes[0] }) as Boolean }
            val held = { url: String -> call(images, "get", url) }
            val wanted = { url: String -> call(images, "wanted", url) as Boolean }
            val sync = { urls: Set<String> -> call(images, "sync", urls) }
            // The app replaces a shown file; the image shows the new bytes once it mounts again.
            val a = "app:/data/a.png"
            if (!load(a) || held(a) != 1.toByte()) out.add("not loaded: $a")
            File(data, "a.png").writeBytes(byteArrayOf(9))
            sync(emptySet())
            if (held(a) != null) out.add("held after its image went: $a")
            sync(setOf(a))
            if (!wanted(a) || !load(a) || held(a) != 9.toByte()) out.add("not reloaded: $a")
            // The last image leaves while the worker is decoding. A later mount must read again.
            val retired = "app:/data/sub/b.png"
            sync(setOf(retired))
            var current = true
            val decode = { bytes: ByteArray ->
                current = false
                sync(emptySet())
                bytes[0]
            }
            call(images, "load", retired, 8, { current }, decode)
            sync(setOf(retired))
            if (!wanted(retired) || held(retired) != null) out.add("cancelled decode was kept: $retired")
            // The app writes a file after its image mounts; the next count of images reads it.
            val late = "app:/data/late.png"
            if (load(late) || wanted(late)) out.add("a miss is read again before the next count")
            File(data, "late.png").writeBytes(byteArrayOf(8))
            sync(setOf(late))
            if (!wanted(late) || !load(late) || held(late) != 8.toByte()) out.add("not shown once written: $late")
            return out
        } finally {
            top.deleteRecursively()
        }
    }

    @JvmStatic
    fun main(args: Array<String>) {
        val real = failures("exact.android.images")
        check(real.isEmpty()) { "AppFiles: $real" }
        for (seed in args) {
            check(failures("exact.android.images.$seed").isNotEmpty()) { "seeded $seed: every case passed" }
        }
        println("AppFilesTest passed; refused ${args.size} seeds")
    }
}
