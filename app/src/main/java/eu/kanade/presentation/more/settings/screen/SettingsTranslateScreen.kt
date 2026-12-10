package eu.kanade.presentation.more.settings.screen

import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import eu.kanade.presentation.more.settings.Preference
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.ui.reader.translator.OcrMode
import eu.kanade.tachiyomi.ui.reader.translator.TranslationCacheStore
import eu.kanade.tachiyomi.ui.reader.translator.TranslationPreferences
import eu.kanade.tachiyomi.ui.reader.translator.TranslationTargetLanguage
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableMap
import tachiyomi.i18n.kmk.KMR
import tachiyomi.presentation.core.util.collectAsState
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

object SettingsTranslateScreen : SearchableSettings {
    @Suppress("unused")
    private fun readResolve(): Any = SettingsTranslateScreen

    @ReadOnlyComposable
    @Composable
    override fun getTitleRes() = KMR.strings.pref_category_auto_translate

    @Composable
    override fun getPreferences(): List<Preference> {
        val context = LocalContext.current
        val preferences = remember { Injekt.get<TranslationPreferences>() }
        val cacheStore = remember(context) { TranslationCacheStore(context) }
        var cacheSizeVersion by remember { mutableIntStateOf(0) }

        val targetLang by preferences.targetLanguage.collectAsState()
        val apiBaseUrl by preferences.apiBaseUrl.collectAsState()
        val apiModel by preferences.apiModel.collectAsState()
        val apiKey by preferences.apiKey.collectAsState()
        val ocrMode by preferences.ocrMode.collectAsState()
        val overlayOpacity by preferences.overlayOpacity.collectAsState()
        val overlayFontScale by preferences.overlayFontScalePct.collectAsState()

        val maskedKeySummary = remember(apiKey) {
            if (apiKey.isBlank()) {
                "Kosong (wajib diisi untuk terjemahan cloud)"
            } else {
                val tail = apiKey.takeLast(4)
                "Tersimpan (••••$tail)"
            }
        }
        val cacheSizeKb = remember(cacheSizeVersion) {
            cacheStore.totalSizeBytes() / 1024L
        }

        return listOf(
            Preference.PreferenceGroup(
                title = "Bahasa & Overlay Reader",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.ListPreference(
                        preference = preferences.targetLanguage,
                        entries = TranslationTargetLanguage.entries
                            .associateWith { it.displayName }
                            .toImmutableMap(),
                        title = "Bahasa target default",
                        subtitle = targetLang.displayName,
                    ),
                    Preference.PreferenceItem.SwitchPreference(
                        preference = preferences.readingOrderRtl,
                        title = "Urutan baca manga (kanan ke kiri)",
                        subtitle = "Aktifkan untuk manga Jepang; matikan untuk manhwa/webtoon atau komik Barat.",
                    ),
                    Preference.PreferenceItem.SwitchPreference(
                        preference = preferences.autoPrefetchChapter,
                        title = "Antrean terjemahan chapter di latar belakang",
                        subtitle = "Terjemahkan halaman berikutnya saat membaca tanpa memblokir UI.",
                    ),
                    Preference.PreferenceItem.SliderPreference(
                        value = overlayOpacity,
                        title = "Opasitas balon overlay",
                        subtitle = "$overlayOpacity%",
                        valueRange = 60..100,
                        onValueChanged = {
                            preferences.overlayOpacity.set(it)
                        },
                    ),
                    Preference.PreferenceItem.SliderPreference(
                        value = overlayFontScale,
                        title = "Skala ukuran teks terjemahan",
                        subtitle = "$overlayFontScale%",
                        valueRange = 75..145,
                        onValueChanged = {
                            preferences.overlayFontScalePct.set(it)
                        },
                    ),
                ),
            ),
            Preference.PreferenceGroup(
                title = "Endpoint OpenAI-Compatible / Sub2API",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.EditTextPreference(
                        preference = preferences.apiBaseUrl,
                        title = "API Base URL",
                        subtitle = apiBaseUrl.ifBlank { "Kosong — contoh: https://api.openai.com/v1 atau endpoint Sub2API Anda" },
                    ),
                    Preference.PreferenceItem.EditTextPreference(
                        preference = preferences.apiModel,
                        title = "Model ID",
                        subtitle = apiModel.ifBlank { "Kosong — contoh: gpt-4o-mini, deepseek-chat, gemini-2.5-flash" },
                    ),
                    Preference.PreferenceItem.EditTextPreference(
                        preference = preferences.apiKey,
                        title = "API Key",
                        subtitle = maskedKeySummary,
                    ),
                ),
            ),
            Preference.PreferenceGroup(
                title = "Privasi: On-Device vs Cloud",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.ListPreference(
                        preference = preferences.ocrMode,
                        entries = OcrMode.entries
                            .associateWith { it.label }
                            .toImmutableMap(),
                        title = "Mode deteksi & OCR",
                        subtitle = ocrMode.label,
                    ),
                    Preference.PreferenceItem.SwitchPreference(
                        preference = preferences.allowSendRawImagesToCloud,
                        title = "Izinkan kirim gambar halaman ke Cloud Vision",
                        subtitle = "Default MATI. Jika mati, deteksi bubble (Rust) & OCR (ML Kit) 100% di perangkat dan hanya teks OCR yang dikirim.",
                        enabled = ocrMode == OcrMode.CLOUD_VISION,
                    ),
                    Preference.PreferenceItem.InfoPreference(
                        title = "Engine lokal aktif: ${RustCoreBridge.engineSummary()}. " +
                            "Data gambar mentah tidak pernah diunggah ke server mana pun kecuali mode Cloud Vision dan izin di atas diaktifkan.",
                    ),
                ),
            ),
            Preference.PreferenceGroup(
                title = "Cache Halaman Lokal",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.TextPreference(
                        title = "Hapus cache terjemahan",
                        subtitle = "Ukuran cache saat ini: ${cacheSizeKb} KB (diindeks per hash halaman).",
                        onClick = {
                            val removed = cacheStore.clearAll()
                            cacheSizeVersion++
                            context.toast("Cache terjemahan dibersihkan ($removed file)")
                        },
                    ),
                ),
            ),
        )
    }
}
