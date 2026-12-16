package eu.kanade.presentation.more.settings.screen.browse

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import cafe.adriel.voyager.navigator.LocalNavigator
import cafe.adriel.voyager.navigator.currentOrThrow
import eu.kanade.presentation.components.AppBar
import eu.kanade.presentation.util.Screen
import eu.kanade.tachiyomi.source.wasm.WasmModuleImporter
import eu.kanade.tachiyomi.util.system.toast
import tachiyomi.presentation.core.screens.EmptyScreen

/**
 * Layar modul WASM source: import .wasm dari file (SAF), daftar modul
 * terpasang di filesDir, hapus modul. Sesudah import/hapus, source
 * dimuat ulang saat aplikasi dibuka lagi (katalog dinamis).
 */
class WasmModulesScreen : Screen() {

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val navigator = LocalNavigator.currentOrThrow
        var modules by remember { mutableStateOf(WasmModuleImporter.listInstalled(context)) }

        val picker = rememberLauncherForActivityResult(
            ActivityResultContracts.OpenDocument(),
        ) { uri ->
            if (uri == null) return@rememberLauncherForActivityResult
            runCatching { WasmModuleImporter.importFromUri(context, uri) }
                .onSuccess {
                    modules = WasmModuleImporter.listInstalled(context)
                    context.toast("Modul ${it.name} terpasang, buka ulang aplikasi")
                }
                .onFailure { context.toast(it.message ?: "Import gagal") }
        }

        Column(Modifier.fillMaxSize()) {
            AppBar(title = "Modul WASM", navigateUp = navigator::pop)
            Button(
                onClick = { picker.launch(arrayOf("*/*")) },
                modifier = Modifier.fillMaxWidth().padding(16.dp),
            ) {
                Text("Import modul .wasm")
            }
            if (modules.isEmpty()) {
                EmptyScreen("Belum ada modul WASM import")
            } else {
                LazyColumn {
                    items(modules, key = { it.file.absolutePath }) { module ->
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text("${module.name} (${module.lang})")
                                Text("${module.baseUrl} • ${module.sizeBytes / 1024} KB")
                            }
                            TextButton(
                                onClick = {
                                    if (WasmModuleImporter.delete(module)) {
                                        modules = WasmModuleImporter.listInstalled(context)
                                        context.toast("Modul ${module.name} dihapus")
                                    }
                                },
                            ) {
                                Text("Hapus")
                            }
                        }
                    }
                }
            }
        }
    }
}
