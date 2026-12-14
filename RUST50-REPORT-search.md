# Rust50 — search

Baseline 616163ae. Checkpoint asli 766e1189. `LibraryScreenModel.kt` applyFilters (429), applySort (619), filterLibrary (1265) dan pencocokan (1345) tetap di Kotlin. Pencarian mencakup id, sumber, tag, tracker, pengecualian dan metadata. Peringkat judul fuzzy bukan pengganti indeks tersebut. `BaseSmartSearchEngine.kt` memakai NormalizedLevenshtein untuk migrasi. Tidak ada baseline identik untuk pipeline fuzzy baru atau streak harian yang ditemukan di library.

`RecommendationSearchHelper.kt` 162–170 menghitung URL per sumber, mengurutkan stabil, lalu mencari objek pertama. `StatsScreenModel.kt` 84–85 menjumlahkan bab setelah deduplikasi dan mengonversi ke Int. Berikut ekstrak benchmark JVM mandiri untuk dua jalur tersebut (SearchBench.kt). Row menggantikan model Android. Pengukuran URL hanya sampai pengurutan.

```kotlin
private data class Row(val url: String, val total: Long, val read: Long)

@Volatile private var sink: Any? = null

fun main() {
    val rows = List(4096) { Row("/m/${it % 1000}", 100L, (it % 100).toLong()) }
    fun measure(name: String, block: () -> Any) {
        repeat(200) { sink = block() }
        val ns = List(31) {
            kotlin.system.measureNanoTime { repeat(10) { sink = block() } } / 10
        }
        println("$name ${ns.sorted()[15]} ns")
    }
    measure("urls") {
        rows.groupingBy(Row::url).eachCount().entries.sortedByDescending { it.value }
    }
    measure("chapters") { rows.sumOf { it.total }.toInt() to rows.sumOf { it.read }.toInt() }
}
```
