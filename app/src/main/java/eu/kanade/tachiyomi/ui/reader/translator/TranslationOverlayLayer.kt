package eu.kanade.tachiyomi.ui.reader.translator

// KMK -->
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
// KMK <--
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustLayoutInputBubble
import eu.kanade.tachiyomi.core.rust.RustLayoutPageRequest
import eu.kanade.tachiyomi.core.rust.RustOverlayRequest
import tachiyomi.presentation.core.theme.Im0oTokens
import kotlin.math.roundToInt

/**
 * Non-destructive draggable speech-bubble overlay rendered on top of the active reader page.
 *
 * - Original comic artwork stays untouched underneath.
 * - Users can drag any bubble to inspect artwork or align text, or tap a bubble to peek at the original Japanese/Korean/English text.
 *
 * Each bubble owns its drag offset and peek flag in a `key(laid.id)` scope, so dragging one bubble
 * recomposes and re-lays out that single bubble instead of every bubble on the page.
 */
@Composable
fun TranslationOverlayLayer(
    pageResult: PageTranslationResult?,
    enabled: Boolean,
    overlaysVisible: Boolean,
    opacityPercent: Int,
    fontScalePercent: Int,
    modifier: Modifier = Modifier,
) {
    if (!enabled || !overlaysVisible || pageResult == null || pageResult.bubbles.isEmpty()) {
        return
    }

    // KMK -->
    val normalized = remember(opacityPercent, fontScalePercent) {
        RustCoreBridge.settingsNormalizeBatch(
            listOf(
                RustCoreBridge.SettingRow(kind = 1, intValue = opacityPercent),
                RustCoreBridge.SettingRow(kind = 3, intValue = fontScalePercent),
            ),
        )
    }
    val alpha = ((normalized?.getOrNull(0)?.intValue ?: opacityPercent.coerceIn(55, 100)) / 100f)
    val fontScale = ((normalized?.getOrNull(1)?.intValue ?: fontScalePercent.coerceIn(70, 150)) / 100f)
    // KMK <--

    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val density = LocalDensity.current
        val vwDp = maxWidth.value.roundToInt().coerceAtLeast(240)
        val vhDp = maxHeight.value.roundToInt().coerceAtLeast(320)
        val vwPx = with(density) { maxWidth.toPx() }
        val vhPx = with(density) { maxHeight.toPx() }

        val laidOut = remember(pageResult.cacheKey, vwDp, vhDp, fontScale) {
            val inputs = pageResult.bubbles.map { bubble ->
                RustLayoutInputBubble(
                    id = bubble.id,
                    rect = bubble.rect,
                    text = bubble.translatedText,
                    font_scale = fontScale,
                )
            }
            // KMK -->
            // layout_bubbles_batch crossing; bridge falls back to the legacy
            // per-page layout (then pure Kotlin) when native is absent.
            RustCoreBridge.layoutBubblesBatch(
                listOf(
                    RustLayoutPageRequest(
                        page_index = pageResult.pageIndex,
                        bubbles = inputs,
                        viewport_width_dp = vwDp,
                        viewport_height_dp = vhDp,
                    ),
                ),
            )[pageResult.pageIndex].orEmpty()
            // KMK <--
        }

        val bubbleMap = remember(pageResult.cacheKey) {
            pageResult.bubbles.associateBy { it.id }
        }

        // KMK -->
        // Viewport-clamped placement from the Rust batch placer; null on
        // native absence/failure keeps the Compose geometry below.
        val placed = remember(pageResult.cacheKey, vwPx, vhPx, fontScale) {
            RustCoreBridge.placeOverlaysBatch(
                listOf(
                    RustOverlayRequest(
                        bubbles = laidOut,
                        viewportWidthPx = vwPx,
                        viewportHeightPx = vhPx,
                        density = density.density,
                    ),
                ),
            )?.firstOrNull()?.associateBy { it.id }
        }
        // KMK <--

        Box(modifier = Modifier.fillMaxSize()) {
            laidOut.forEach { laid ->
                key(laid.id) {
                    val sourceBubble = bubbleMap[laid.id]
                    // KMK -->
                    val placement = placed?.get(laid.id)
                    val targetWidthDp = placement?.let { (it.width / density.density).dp }
                        ?: (laid.rect.width * vwDp).dp.coerceIn(76.dp, 260.dp)
                    // KMK <--
                    var drag by remember(laid.id) { mutableStateOf(Offset.Zero) }
                    var showSourcePeek by remember(laid.id) { mutableStateOf(false) }
                    val displayText = if (showSourcePeek && sourceBubble != null && sourceBubble.sourceText.isNotBlank()) {
                        sourceBubble.sourceText
                    } else {
                        laid.lines.joinToString("\n")
                    }

                    Surface(
                        modifier = Modifier
                            .offset {
                                // KMK -->
                                if (placement != null) {
                                    IntOffset(
                                        (placement.x + drag.x).roundToInt(),
                                        (placement.y + drag.y).roundToInt(),
                                    )
                                } else {
                                    // KMK <--
                                    IntOffset(
                                        (laid.rect.left * vwPx + drag.x).roundToInt(),
                                        (laid.rect.top * vhPx + drag.y).roundToInt(),
                                    )
                                    // KMK -->
                                }
                                // KMK <--
                            }
                            .sizeIn(minWidth = 48.dp, minHeight = 48.dp)
                            .widthIn(min = 68.dp, max = targetWidthDp)
                            .pointerInput(laid.id) {
                                detectDragGestures { change, dragAmount ->
                                    change.consume()
                                    drag += dragAmount
                                }
                            }
                            .clickable(role = Role.Button) {
                                showSourcePeek = !showSourcePeek
                            }
                            .semantics {
                                contentDescription = if (showSourcePeek) {
                                    "Teks asli: $displayText"
                                } else {
                                    "Terjemahan: $displayText"
                                }
                            },
                        shape = RoundedCornerShape(Im0oTokens.RadiusMd),
                        color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = alpha),
                        border = BorderStroke(
                            width = Im0oTokens.HairlineWidth,
                            color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.85f),
                        ),
                    ) {
                        Column(
                            modifier = Modifier.padding(
                                horizontal = laid.horizontal_padding_dp.dp,
                                vertical = laid.vertical_padding_dp.dp,
                            ),
                        ) {
                            Text(
                                text = displayText,
                                color = MaterialTheme.colorScheme.onSurface,
                                // KMK -->
                                fontSize = (placement?.fontSizeSp ?: laid.font_size_sp).sp,
                                // KMK <--
                                lineHeight = laid.line_height_sp.sp,
                                fontWeight = FontWeight.Medium,
                                textAlign = TextAlign.Center,
                            )
                        }
                    }
                }
            }
        }
    }
}
