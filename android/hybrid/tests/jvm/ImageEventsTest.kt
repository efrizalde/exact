package exact.android

import android.content.ContextWrapper
import exact.android.images.IMAGE_ERROR
import exact.android.images.IMAGE_LOAD
import exact.android.images.ImageResults
import exact.android.images.ImageStore
import java.awt.image.BufferedImage
import java.io.File
import java.nio.file.Files
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import javax.imageio.ImageIO

internal object ImageEventsTest {
    fun run() {
        val root = Files.createTempDirectory("image-events").toFile()
        val context = object : ContextWrapper(null) {
            override fun getCacheDir(): File = root
            override fun getFilesDir(): File = File(root, "files")
        }
        val assets = File(root, "app_assets").apply { mkdir() }
        File(assets, "broken.png").writeText("broken")
        ImageIO.write(BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB), "png", File(assets, "good.png"))
        val replies = LinkedBlockingQueue<(HttpReply) -> Unit>()
        val transport = HttpTransport(object : HttpBackend {
            override fun execute(
                method: String,
                url: String,
                headers: List<Pair<String, String>>,
                body: ByteArray,
                maxBytes: Int,
                priority: Int,
                onDone: (HttpReply) -> Unit,
            ): HttpCallHandle {
                if (url.endsWith("offline.png")) throw java.io.IOException("offline")
                replies.add { reply ->
                    check(priority == HTTP_PRIORITY_HIGH) { "viewport image priority $priority for $url" }
                    onDone(reply)
                }
                return object : HttpCallHandle {
                    override fun cancel() {}
                }
            }
        }, false)
        val ready = LinkedBlockingQueue<Unit>()
        val store = ImageStore(context, context.assets, transport, { it }) { ready.add(Unit) }
        try {
            val scene = SceneState()
            val delivered = ArrayList<String>()
            val pending = ArrayDeque<(Boolean) -> Unit>()
            store.results = ImageResults(scene) { rev, id, gen, event, settle ->
                delivered.add("$rev/$id/$gen/$event")
                pending.addLast(settle)
            }
            fun show(vararg nodes: Pair<Int, String>, generation: Int = 1, transparentParent: Boolean = false) {
                scene.revision++
                scene.nodes.clear()
                scene.imageNodesByUrl.clear()
                for ((id, url) in nodes) {
                    scene.nodes[id] = SceneNode(id).also {
                        it.kind = KIND_IMAGE
                        it.generation = generation
                        it.imageUrl = url
                        it.width = 32f
                        it.height = 32f
                    }
                    scene.imageNodesByUrl.getOrPut(url) { linkedSetOf() }.add(id)
                }
                if (transparentParent) {
                    scene.nodes[4] = SceneNode(4).apply { opacity = 0f }
                    scene.nodes.getValue(1).parentId = 4
                }
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            }
            fun drain() {
                check(ready.poll(5, TimeUnit.SECONDS) != null) { "no terminal image result at revision ${scene.revision}" }
                store.drainReadyUrls(ArrayList())
            }
            fun expect(expected: String, retry: Boolean = false) {
                check(delivered.singleOrNull() == expected) { "expected $expected, got $delivered" }
                delivered.clear()
                pending.removeFirst()(retry)
            }

            val missing = 1 to "assets/missing.png"
            val broken = 1 to "assets/broken.png"
            val good = 1 to "assets/good.png"
            show(missing)
            drain()
            expect("1/1/1/$IMAGE_ERROR")
            show(missing)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty())
            show(broken)
            drain()
            expect("3/1/1/$IMAGE_ERROR")
            show(good)
            drain()
            expect("4/1/1/$IMAGE_LOAD")
            show(1 to "https://example.invalid/offline.png")
            drain()
            expect("5/1/1/$IMAGE_ERROR")

            // Cached outcomes for the same node are queued before the next frame.
            show(missing)
            show(good)
            drain()
            expect("7/1/1/$IMAGE_LOAD")
            show(missing)
            show()
            drain()
            check(delivered.isEmpty())
            show(broken)
            show(broken, generation = 2)
            drain()
            expect("11/1/2/$IMAGE_ERROR")

            // The first handler can retire the second target before the owner settles.
            show(missing, 2 to missing.second)
            drain()
            show(missing, 2 to good.second)
            expect("12/1/1/$IMAGE_ERROR")
            drain()
            expect("13/2/1/$IMAGE_LOAD", retry = true)
            expect("13/2/1/$IMAGE_LOAD")

            // The second node keeps the shared HTTP flight alive after the first changes source.
            val remote = "https://example.invalid/shared.png"
            show(1 to remote, 2 to remote)
            val reply = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            show(good, 2 to remote)
            reply(HttpReply(404, emptyList(), null))
            drain()
            expect("15/1/1/$IMAGE_LOAD")
            expect("15/2/1/$IMAGE_ERROR")

            show(1 to "symbol:unavailable")
            drain()
            expect("16/1/1/$IMAGE_ERROR")
            show(1 to "exact-vec:0,0,24,24,1:M0,0;L1,1;Z;")
            drain()
            expect("17/1/1/$IMAGE_LOAD")

            // A covered route cannot accept the cached failure. Its sibling can still load.
            fun cover(covered: Boolean) {
                scene.revision++
                scene.nodes[3] = SceneNode(3).apply { flags = if (covered) FLAG_COVERED else 0 }
                scene.nodes.getValue(1).parentId = 3
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            }
            show(missing, 2 to good.second)
            cover(true)
            drain()
            expect("19/2/1/$IMAGE_LOAD")
            check(delivered.isEmpty()) { "covered image posted $delivered" }
            cover(false)
            drain()
            expect("20/1/1/$IMAGE_ERROR")
            cover(true)
            cover(false)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty()) { "an accepted result was replayed" }

            // Both listeners share a response while the first is temporarily inert.
            val shared = "https://example.invalid/inert.png"
            show(1 to shared, 2 to shared)
            val finish = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            scene.nodes.getValue(1).inert = true
            finish(HttpReply(404, emptyList(), null))
            drain()
            expect("23/2/1/$IMAGE_ERROR")
            check(delivered.isEmpty())
            scene.nodes.getValue(1).inert = false
            scene.revision++
            syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            drain()
            expect("24/1/1/$IMAGE_ERROR")

            // A publication can disable the target before the owner retries its result.
            show(good)
            drain()
            scene.nodes.getValue(1).flags = FLAG_DISABLED
            scene.revision++
            syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            expect("25/1/1/$IMAGE_LOAD", retry = true)
            check(delivered.isEmpty()) { "disabled image retried $delivered" }
            show(good)
            drain()
            expect("27/1/1/$IMAGE_LOAD")

            show(missing)
            cover(true)
            drain()
            check(delivered.isEmpty())
            show(good)
            drain()
            expect("30/1/1/$IMAGE_LOAD")

            val data = File(context.filesDir, "data").apply { mkdirs() }
            val png = File(assets, "good.png")
            png.copyTo(File(data, "held.png"))
            val held = "app:/data/held.png"
            show(1 to held)
            drain()
            expect("31/1/1/$IMAGE_LOAD")
            show(1 to held, 2 to held)
            drain()
            expect("32/2/1/$IMAGE_LOAD")

            val late = 1 to "app:/data/late.png"
            show(late)
            drain()
            expect("33/1/1/$IMAGE_ERROR")
            png.copyTo(File(data, "late.png"))
            show(late, generation = 2)
            drain()
            expect("34/1/2/$IMAGE_LOAD")
            File(root, "cache").mkdirs()
            File(root, "cache/held.png").writeText("broken")
            show(1 to "app:/cache/held.png")
            drain()
            expect("35/1/1/$IMAGE_ERROR")

            // The handler can be what makes a transparent parent visible.
            png.copyTo(File(assets, "faded.png"))
            fun reveal() {
                scene.nodes.getValue(4).opacity = 1f
                scene.revision++
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
                store.drainReadyUrls(ArrayList())
                check(delivered.isEmpty()) { "revealed image re-posted $delivered" }
            }
            show(1 to "assets/faded.png", transparentParent = true)
            drain()
            expect("36/1/1/$IMAGE_LOAD")
            reveal()
            show(1 to "https://example.invalid/faded.png", transparentParent = true)
            val fail = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            fail(HttpReply(404, emptyList(), null))
            drain()
            expect("38/1/1/$IMAGE_ERROR")
            reveal()

            // Closing a dialog leaves its nodes mounted. A sibling still needs the same download.
            fun dialog(open: Boolean) {
                scene.revision++
                scene.nodes[3] = SceneNode(3).apply { flags = FLAG_DIALOG_ROOT }
                scene.nodes.getValue(1).parentId = 3
                syncSceneImageDemands(scene, store, 1f, 100f, 100f) { it == 3 && open }
            }
            val photo = "https://example.invalid/photo.png"
            show(1 to photo, 2 to photo)
            val respond = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            dialog(true)
            dialog(false)
            respond(HttpReply(200, listOf("Cache-Control" to "no-store"), png.readBytes()))
            drain()
            expect("42/2/1/$IMAGE_LOAD")
            check(delivered.isEmpty()) { "closed dialog received $delivered" }
            dialog(true)
            drain()
            expect("43/1/1/$IMAGE_LOAD")

            // Only the second A can report, behind the sibling queued during B.
            show(good)
            show(missing, 2 to missing.second)
            show(good, 2 to missing.second)
            drain()
            expect("46/2/1/$IMAGE_ERROR")
            expect("46/1/1/$IMAGE_LOAD")

            show(1 to ":exact-vec:missing")
            drain()
            expect("47/1/1/$IMAGE_ERROR")

            show(missing)
            store.shutdown()
            drain()
            check(delivered.isEmpty() && pending.isEmpty())
        } finally {
            store.shutdown()
            transport.shutdown()
            root.deleteRecursively()
        }
    }
}
