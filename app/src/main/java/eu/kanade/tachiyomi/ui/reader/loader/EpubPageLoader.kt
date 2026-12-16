package eu.kanade.tachiyomi.ui.reader.loader

import com.hippo.unifile.UniFile
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import mihon.core.archive.EpubReader

/**
 * Loader used to load a chapter from a .epub file.
 */
internal class EpubPageLoader(
    private val reader: EpubReader,
    private val epubFile: UniFile? = null,
) : PageLoader() {

    override var isLocal: Boolean = true

    override suspend fun getPages(): List<ReaderPage> {
        // KMK Wave 4: ordered image paths from the Rust EPUB parser when the
        // file is small enough to read whole; Kotlin EpubReader fallback.
        val rustPaths = epubFile?.let { file ->
            runCatching {
                val length = file.length()
                if (length in 1..MAX_RUST_EPUB_BYTES) {
                    val bytes = file.openInputStream().use { it.readBytes() }
                    RustCoreBridge.epubParseMetadata(bytes)?.imagePaths
                        ?.takeIf { paths ->
                            paths.isNotEmpty() &&
                                reader.getInputStream(paths.first())?.use { true } == true
                        }
                } else {
                    null
                }
            }.getOrNull()
        }
        return (rustPaths ?: reader.getImagesFromPages()).mapIndexed { i, path ->
            ReaderPage(i).apply {
                stream = { reader.getInputStream(path)!! }
                status = Page.State.Ready
            }
        }
    }

    override suspend fun loadPage(page: ReaderPage) {
        check(!isRecycled)
    }

    override fun recycle() {
        super.recycle()
        reader.close()
    }

    private companion object {
        const val MAX_RUST_EPUB_BYTES = 64L * 1024 * 1024
    }
}
