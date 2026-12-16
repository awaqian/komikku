package eu.kanade.tachiyomi.telemetry

import eu.kanade.tachiyomi.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import kotlin.time.Duration.Companion.minutes

/**
 * Anonymous usage counter: sends only app version, event name and timestamp.
 * No device id, account, IP-derived data or any personal data is included.
 * Every failure is swallowed silently so telemetry can never break the app.
 */
object TelemetryReporter {

    private const val ENDPOINT = "https://komikku-analytics.goldss1.workers.dev/event"
    private val heartbeatInterval = 30.minutes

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
            val body = JSONObject()
                .put("app_version", BuildConfig.VERSION_NAME)
                .put("event", event)
                .put("timestamp", System.currentTimeMillis() / 1000)
                .toString()
            val connection = URL(ENDPOINT).openConnection() as HttpURLConnection
            try {
                connection.requestMethod = "POST"
                connection.connectTimeout = 5_000
                connection.readTimeout = 5_000
                connection.doOutput = true
                connection.setRequestProperty("Content-Type", "application/json")
                connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
                connection.responseCode // drain; result intentionally ignored
            } finally {
                connection.disconnect()
            }
        }
        // Silent fallback: telemetry must never surface errors to the user.
    }
}
