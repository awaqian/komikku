package eu.kanade.tachiyomi.ui.reader.translator

import tachiyomi.core.common.preference.Preference
import tachiyomi.core.common.preference.PreferenceStore
import tachiyomi.core.common.preference.getEnum

/**
 * Preferences for the non-destructive comic auto-translate overlay.
 *
 * All API credentials default to empty strings so nothing is hardcoded and
 * no page data or text leaves the device unless the user configures an endpoint.
 */
class TranslationPreferences(
    preferenceStore: PreferenceStore,
) {
    val targetLanguage: Preference<TranslationTargetLanguage> = preferenceStore.getEnum(
        "komikku_translate_target_lang",
        TranslationTargetLanguage.INDONESIAN,
    )

    val apiBaseUrl: Preference<String> = preferenceStore.getString(
        "komikku_translate_api_base_url",
        "",
    )

    val apiModel: Preference<String> = preferenceStore.getString(
        "komikku_translate_api_model",
        "",
    )

    val apiKey: Preference<String> = preferenceStore.getString(
        "komikku_translate_api_key",
        "",
    )

    val ocrMode: Preference<OcrMode> = preferenceStore.getEnum(
        "komikku_translate_ocr_mode",
        OcrMode.ON_DEVICE_MLKIT,
    )

    /**
     * Explicit opt-in gate before any resized page image bytes may be sent to a
     * remote Vision LLM endpoint. Default is false (text-only OCR on device).
     */
    val allowSendRawImagesToCloud: Preference<Boolean> = preferenceStore.getBoolean(
        "komikku_translate_allow_cloud_images",
        false,
    )

    val readingOrderRtl: Preference<Boolean> = preferenceStore.getBoolean(
        "komikku_translate_rtl_order",
        true,
    )

    val autoPrefetchChapter: Preference<Boolean> = preferenceStore.getBoolean(
        "komikku_translate_prefetch_chapter",
        true,
    )

    val overlayOpacity: Preference<Int> = preferenceStore.getInt(
        "komikku_translate_overlay_opacity_pct",
        94,
    )

    val overlayFontScalePct: Preference<Int> = preferenceStore.getInt(
        "komikku_translate_font_scale_pct",
        100,
    )
}
