package tachiyomi.core.common.util.system

/**
 * Utility functions for URL handling and validation
 */
object UrlUtils {

    /**
     * Detects if a URL string represents an online resource (not local storage)
     *
     * @param url The URL string to check
     * @return true if the URL is online, false if it's local storage or invalid
     */
    fun isOnlineUrl(url: String?): Boolean {
        if (url.isNullOrBlank()) return false

        val trimmedUrl = url.trim()

        // Check for common online URL schemes
        return when {
            // Standard HTTP/HTTPS URLs
            trimmedUrl.startsWith("http://", ignoreCase = true) -> true
            trimmedUrl.startsWith("https://", ignoreCase = true) -> true

            // FTP URLs (less common but still online)
            trimmedUrl.startsWith("ftp://", ignoreCase = true) -> true
            trimmedUrl.startsWith("ftps://", ignoreCase = true) -> true

            // If none of the above patterns match, assume it's not a valid local URL
            else -> false
        }
    }

}
