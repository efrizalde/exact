// Native Android audio-slice session adapter for `@exact/media`
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Conforms directly to generated `ExactMediaAudioSlice` (`package exact.modules.exact_media`)
// with zero camera imports linked (P9).
package exact.modules.exact_media

import android.content.Context
import android.media.MediaRecorder
import android.os.Build
import android.os.SystemClock
import exact.runtime.CallContext
import java.io.File
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Session-scoped Android audio capture adapter conforming to [ExactMediaAudioSlice] (P12).
 */
class ExactMediaSession(
    private val context: Context,
    private val tempDir: File = context.cacheDir,
) : ExactMediaAudioSlice, AutoCloseable {
    companion object {
        const val PACKAGE_ID: String = "@exact/media"
        const val SLICE_NAME: String = "audio"
        const val MAX_RECORDING_DURATION_MS: Int = 10 * 60 * 1000
        const val MAX_CAPTURE_BYTES: Long = 64L * 1024L * 1024L
    }

    private val destroyed = AtomicBoolean(false)
    private val lock = Any()
    private var activeRecorder: MediaRecorder? = null
    private var startedAtMs: Long = 0L
    private val tempFiles = CopyOnWriteArrayList<File>()

    override suspend fun startAudioRecording(
        context: CallContext,
        args: ExactMedia_StartAudioRecordingArgs,
    ) {
        args.validate()
        synchronized(lock) {
            ensureAlive()
            check(activeRecorder == null) {
                "AlreadyRecording: audio recording already active in session"
            }
            val outFile = File(tempDir, "exact-media-${UUID.randomUUID()}.m4a")
            tempFiles.add(outFile)
            val recorder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                MediaRecorder(this.context.applicationContext)
            } else {
                @Suppress("DEPRECATION")
                MediaRecorder()
            }
            try {
                recorder.setAudioSource(MediaRecorder.AudioSource.MIC)
                recorder.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
                recorder.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
                recorder.setAudioSamplingRate(48_000)
                recorder.setMaxDuration(MAX_RECORDING_DURATION_MS)
                recorder.setMaxFileSize(MAX_CAPTURE_BYTES)
                recorder.setOutputFile(outFile.absolutePath)
                recorder.prepare()
                recorder.start()
                activeRecorder = recorder
                startedAtMs = SystemClock.elapsedRealtime()
            } catch (t: Throwable) {
                runCatching { recorder.release() }
                outFile.delete()
                tempFiles.remove(outFile)
                throw t
            }
        }
    }

    override suspend fun stopAudioRecording(
        context: CallContext,
        args: ExactMedia_StopAudioRecordingArgs,
    ): RecordingOutput {
        args.validate()
        synchronized(lock) {
            ensureAlive()
            val recorder = activeRecorder ?: error("NotRecording: no active recording in session")
            activeRecorder = null
            runCatching { recorder.stop() }
            runCatching { recorder.release() }
            val elapsed = (SystemClock.elapsedRealtime() - startedAtMs)
                .coerceIn(0L, MAX_RECORDING_DURATION_MS.toLong())
            // `OutputFormat.MPEG_4` writes one `moov` box when the recording stops, not
            // fragments, so a recording cut short is unplayable.
            return RecordingOutput(path = null, durationMs = elapsed, fragmentedMp4 = false)
        }
    }

    override fun destroy(sessionId: Long) {
        if (!destroyed.compareAndSet(false, true)) {
            return
        }
        synchronized(lock) {
            activeRecorder?.let { rec ->
                runCatching { rec.stop() }
                runCatching { rec.release() }
            }
            activeRecorder = null
        }
        val files = tempFiles.toList()
        tempFiles.clear()
        for (file in files) {
            file.delete()
        }
    }

    override fun close() = destroy(0L)

    private fun ensureAlive() {
        check(!destroyed.get()) { "$PACKAGE_ID session is destroyed" }
    }
}
