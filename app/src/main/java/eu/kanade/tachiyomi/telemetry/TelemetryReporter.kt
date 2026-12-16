package eu.kanade.tachiyomi.telemetry

import eu.kanade.tachiyomi.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import kotlin.time.Duration.Companion.minutes

/**
 * Anonymous usage counter: sends only app version, event name and timestamp.
 * No device id, account, IP-derived data or any personal data is included.
 * Requests are HMAC-SHA256 signed so the endpoint is not publicly writable;
 * the signing key is stored split and XOR-obfuscated (not plaintext). Note:
 * any secret shipped in an APK can be extracted by a determined attacker —
 * this raises the bar against casual abuse, it is not absolute secrecy.
 * Every failure is swallowed silently so telemetry can never break the app.
 */
object TelemetryReporter {

    private const val ENDPOINT = "https://komikku-analytics.goldss1.workers.dev/event"
    private val heartbeatInterval = 30.minutes

    private val part1 = intArrayOf(98, 28, 252, 143, 178, 150, 37, 2, 106, 21, 245, 150, 247, 139, 111, 74)
    private val part2 = intArrayOf(93, 99, 79, 248, 222, 228, 144, 36, 7, 101, 70, 163, 210, 169, 136, 61)
    private val part3 = intArrayOf(148, 163, 210, 53, 17, 114, 2, 180, 171, 143, 184, 158, 43, 89, 96, 30)
    private val part4 = intArrayOf(46, 93, 97, 18, 163, 134, 228, 150, 33, 86, 41, 12, 239, 157, 249, 221)
    private val partKeys = intArrayOf(90, 60, 167, 25)

    private fun signingKey(): ByteArray {
        val parts = listOf(part1, part2, part3, part4)
        val out = ByteArray(parts.sumOf { it.size })
        parts.forEachIndexed { p, part ->
            part.forEachIndexed { i, v ->
                out[i * parts.size + p] = (v xor ((partKeys[p] + i * 31) and 0xFF)).toByte()
            }
        }
        return out
    }

    private fun signature(timestampSeconds: Long, body: String): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(signingKey(), "HmacSHA256"))
        return mac.doFinal("$timestampSeconds.$body".toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }
    }

    /**
     * Sends `app_open` once, then `heartbeat` every [heartbeatInterval] while
     * the process lives. [isEnabled] is re-checked before every send so
     * toggling PrivacyPreferences.analytics off stops reporting immediately.
     */
    fun start(scope: CoroutineScope, isEnabled: () -> Boolean) {
        scope.launch(Dispatchers.IO) {
            if (isEnabled()) send("app_open")
            while (true) {
                delay(heartbeatInterval)
                if (isEnabled()) send("heartbeat")
            }
        }
    }

    private fun send(event: String) {
        runCatching {
            val timestampSeconds = System.currentTimeMillis() / 1000
            val body = JSONObject()
                .put("app_version", BuildConfig.VERSION_NAME)
                .put("event", event)
                .put("timestamp", timestampSeconds)
                .toString()
            val connection = URL(ENDPOINT).openConnection() as HttpURLConnection
            try {
                connection.requestMethod = "POST"
                connection.connectTimeout = 5_000
                connection.readTimeout = 5_000
                connection.doOutput = true
                connection.setRequestProperty("Content-Type", "application/json")
                connection.setRequestProperty("X-Komikku-Timestamp", timestampSeconds.toString())
                connection.setRequestProperty(
                    "X-Komikku-Signature",
                    signature(timestampSeconds, body),
                )
                connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
                connection.responseCode // drain; result intentionally ignored
            } finally {
                connection.disconnect()
            }
        }
        // Silent fallback: telemetry must never surface errors to the user.
    }
}
