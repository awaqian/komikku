package eu.kanade.presentation.more.settings.screen

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import eu.kanade.presentation.more.settings.Preference
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.ui.reader.translator.OpenAiCompatibleTranslator
import eu.kanade.tachiyomi.ui.reader.translator.TranslationCacheStore
import eu.kanade.tachiyomi.ui.reader.translator.TranslationPreferences
import eu.kanade.tachiyomi.ui.reader.translator.TranslationTargetLanguage
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.collections.immutable.persistentListOf
import kotlinx.collections.immutable.toImmutableMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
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

        // KMK -->
        val scope = rememberCoroutineScope()
        val translator = remember(preferences) {
            OpenAiCompatibleTranslator(Injekt.get<NetworkHelper>().client, preferences)
        }
        var availableModels by remember { mutableStateOf<List<String>>(emptyList()) }
        var showModelDialog by remember { mutableStateOf(false) }
        var modelFetchInProgress by remember { mutableStateOf(false) }
        var connectionStatus by remember { mutableStateOf<String?>(null) }

        fun fetchModels(onDone: (List<String>) -> Unit) {
            if (modelFetchInProgress) return
            modelFetchInProgress = true
            connectionStatus = "Menghubungi server…"
            scope.launch {
                try {
                    val models = translator.fetchAvailableModels()
                    availableModels = models
                    connectionStatus = if (models.isEmpty()) {
                        "Server terhubung, tetapi tidak mengembalikan model apa pun."
                    } else {
                        "${models.size} model tersedia dari server."
                    }
                    onDone(models)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    connectionStatus = e.message ?: "Gagal mengambil daftar model."
                    context.toast(connectionStatus!!)
                } finally {
                    modelFetchInProgress = false
                }
            }
        }
        // KMK <--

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
                    // KMK -->
                    Preference.PreferenceItem.TextPreference(
                        title = "Pilih model dari server",
                        subtitle = connectionStatus
                            ?: "Ambil daftar model dari GET /v1/models memakai Base URL dan API Key di atas.",
                        enabled = !modelFetchInProgress,
                        onClick = {
                            fetchModels { models ->
                                if (models.isNotEmpty()) showModelDialog = true
                            }
                        },
                    ),
                    Preference.PreferenceItem.TextPreference(
                        title = "Tes koneksi",
                        subtitle = "Periksa Base URL dan API Key dengan mengambil daftar model dari server.",
                        enabled = !modelFetchInProgress,
                        onClick = {
                            if (!modelFetchInProgress) {
                                modelFetchInProgress = true
                                connectionStatus = "Menghubungi server…"
                                scope.launch {
                                    try {
                                        connectionStatus = translator.testConnection()
                                        context.toast(connectionStatus!!)
                                    } catch (e: CancellationException) {
                                        throw e
                                    } catch (e: Exception) {
                                        connectionStatus = e.message ?: "Tes koneksi gagal."
                                        context.toast(connectionStatus!!)
                                    } finally {
                                        modelFetchInProgress = false
                                    }
                                }
                            }
                        },
                    ),
                    Preference.PreferenceItem.CustomPreference(
                        title = "Daftar model",
                        content = {
                            if (showModelDialog) {
                                AlertDialog(
                                    onDismissRequest = { showModelDialog = false },
                                    title = { Text("Pilih model") },
                                    text = {
                                        Column {
                                            Text(
                                                "Model terpilih saat ini: " +
                                                    apiModel.ifBlank { "(belum dipilih)" },
                                            )
                                            LazyColumn {
                                                items(availableModels) { model ->
                                                    Text(
                                                        text = model,
                                                        modifier = Modifier
                                                            .fillMaxWidth()
                                                            .clickable {
                                                                preferences.apiModel.set(model)
                                                                showModelDialog = false
                                                                context.toast("Model dipilih: $model")
                                                            }
                                                            .padding(vertical = 12.dp),
                                                    )
                                                }
                                            }
                                        }
                                    },
                                    confirmButton = {
                                        TextButton(onClick = { showModelDialog = false }) {
                                            Text("Tutup")
                                        }
                                    },
                                )
                            }
                        },
                    ),
                    // KMK <--
                ),
            ),
            // KMK -->
            Preference.PreferenceGroup(
                title = "Privasi: OCR On-Device",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.InfoPreference(
                        title = "Deteksi bubble (Rust) & OCR (ML Kit) 100% di perangkat; hanya teks OCR yang dikirim ke API terjemahan. Gambar halaman tidak pernah diunggah. Engine lokal aktif: ${RustCoreBridge.engineSummary()}.",
                    ),
                ),
            ),
            // KMK <--
            Preference.PreferenceGroup(
                title = "Cache Halaman Lokal",
                preferenceItems = persistentListOf(
                    Preference.PreferenceItem.TextPreference(
                        title = "Hapus cache terjemahan",
                        subtitle = "Ukuran cache saat ini: $cacheSizeKb KB (diindeks per hash halaman).",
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
