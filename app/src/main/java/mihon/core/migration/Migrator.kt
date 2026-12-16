package mihon.core.migration

// KMK -->
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
// KMK <--
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking

object Migrator {

    private var result: Deferred<Boolean>? = null
    val scope = CoroutineScope(Dispatchers.IO + Job())

    fun initialize(
        old: Int,
        new: Int,
        migrations: List<Migration>,
        dryrun: Boolean = false,
        onMigrationComplete: () -> Unit,
    ) {
        val migrationContext = MigrationContext(dryrun)
        val migrationJobFactory = MigrationJobFactory(migrationContext, scope)
        // KMK -->
        // Rust plans the whole list in one crossing; any native failure or
        // shape mismatch falls back to the Kotlin strategy factory below.
        val plan = RustCoreBridge.planMigrationBatch(old, new, migrations.map { it.version })
        if (plan != null) {
            result = if (plan.strategy == 0) {
                NoopMigrationStrategy(false)(migrations)
            } else {
                DefaultMigrationStrategy(migrationJobFactory, onMigrationComplete, scope)(
                    plan.runIndices.map { migrations[it] },
                )
            }
            return
        }
        // KMK <--
        val migrationStrategyFactory = MigrationStrategyFactory(migrationJobFactory, onMigrationComplete)
        val strategy = migrationStrategyFactory.create(old, new)
        result = strategy(migrations)
    }

    suspend fun await(): Boolean {
        val result = result ?: CompletableDeferred(false)
        return result.await()
    }

    fun release() {
        result = null
    }

    fun awaitAndRelease(): Boolean = runBlocking {
        await().also { release() }
    }
}
