package eu.kanade.presentation.more.settings.screen.browse

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import cafe.adriel.voyager.navigator.LocalNavigator
import cafe.adriel.voyager.navigator.currentOrThrow
import eu.kanade.presentation.components.AppBar
import eu.kanade.presentation.util.Screen
import eu.kanade.tachiyomi.source.worker.WorkerCatalogStore
import eu.kanade.tachiyomi.util.system.toast
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import tachiyomi.presentation.core.screens.EmptyScreen

/**
 * Layar mode Worker: tempel link Worker, katalog source-nya langsung
 * terpasang (protokol komikku-worker/1, template di worker-template/).
 * Sesudah tambah/hapus, source dimuat ulang saat aplikasi dibuka lagi.
 */
class WorkerSourcesScreen : Screen() {

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val navigator = LocalNavigator.currentOrThrow
        val scope = rememberCoroutineScope()
        var link by remember { mutableStateOf("") }
        var busy by remember { mutableStateOf(false) }
        var entries by remember { mutableStateOf(WorkerCatalogStore.list(context)) }

        Column(Modifier.fillMaxSize()) {
            AppBar(title = "Source Worker", navigateUp = navigator::pop)
            OutlinedTextField(
                value = link,
                onValueChange = { link = it },
                label = { Text("Link Worker, mis. https://komikku-sources.nama.workers.dev") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            )
            Button(
                enabled = !busy && link.isNotBlank(),
                onClick = {
                    busy = true
                    scope.launch {
                        val result = withContext(Dispatchers.IO) {
                            runCatching { WorkerCatalogStore.add(context, link) }
                        }
                        busy = false
                        result
                            .onSuccess {
                                entries = WorkerCatalogStore.list(context)
                                link = ""
                                context.toast(
                                    "${it.sources.size} source Worker terpasang, buka ulang aplikasi",
                                )
                            }
                            .onFailure { context.toast(it.message ?: "Link Worker gagal") }
                    }
                },
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            ) {
                Text(if (busy) "Mengambil katalog..." else "Tambah katalog Worker")
            }
            if (entries.isEmpty()) {
                EmptyScreen("Belum ada katalog Worker")
            } else {
                LazyColumn {
                    items(entries, key = { it.link }) { entry ->
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(entry.link)
                                Text(
                                    entry.sources.joinToString(", ") {
                                        it.optString("name")
                                    },
                                )
                            }
                            TextButton(
                                onClick = {
                                    WorkerCatalogStore.remove(context, entry.link)
                                    entries = WorkerCatalogStore.list(context)
                                    context.toast("Katalog Worker dihapus, buka ulang aplikasi")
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
