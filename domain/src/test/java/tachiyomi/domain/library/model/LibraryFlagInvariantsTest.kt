package tachiyomi.domain.library.model

import io.kotest.matchers.shouldBe
import io.kotest.matchers.shouldNotBe
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.parallel.Execution
import org.junit.jupiter.api.parallel.ExecutionMode
import tachiyomi.domain.category.model.Category

/**
 * Property tests for the bit-flag encoding used by library sort / display preferences.
 *
 * [LibraryFlagsTest] spot-checks five hand-picked encodings. These tests instead enumerate every
 * legal value of the enums and assert the properties that the rest of the app relies on when it
 * stores a preference as a single `Long` and reads it back:
 *
 *  - round-trip: encoding a value and decoding it returns the same value;
 *  - coverage: an encoded value carries no bits outside its own mask, so it cannot corrupt a
 *    neighbouring field packed into the same `Long`;
 *  - disjointness: no two enum entries claim the same bits, so decoding is unambiguous;
 *  - totality: decoding never throws, whatever the stored `Long`/`String` happens to be.
 */
@Execution(ExecutionMode.CONCURRENT)
class LibraryFlagInvariantsTest {

    private val allSorts: List<LibrarySort> = LibrarySort.types.flatMap { type ->
        LibrarySort.directions.map { direction -> LibrarySort(type, direction) }
    }

    @Test
    fun `every sort round-trips through its flag`() {
        for (sort in allSorts) {
            LibrarySort.valueOf(sort.flag) shouldBe sort
        }
    }

    @Test
    fun `every sort round-trips through its serialized form`() {
        for (sort in allSorts) {
            LibrarySort.deserialize(sort.serialize()) shouldBe sort
        }
    }

    @Test
    fun `every sort round-trips through the Serializer facade`() {
        for (sort in allSorts) {
            LibrarySort.Serializer.deserialize(LibrarySort.Serializer.serialize(sort)) shouldBe sort
        }
    }

    @Test
    fun `sort flags never set bits outside their mask`() {
        for (sort in allSorts) {
            sort.flag and sort.mask shouldBe sort.flag
            sort.flag and sort.mask.inv() shouldBe 0L
        }
    }

    @Test
    fun `type and direction masks are disjoint`() {
        LibrarySort.Type.Alphabetical.mask and LibrarySort.Direction.Ascending.mask shouldBe 0L
    }

    @Test
    fun `distinct enum entries have distinct flags`() {
        val typeFlags = LibrarySort.types.map { it.flag }
        typeFlags.size shouldBe typeFlags.toSet().size

        val directionFlags = LibrarySort.directions.map { it.flag }
        directionFlags.size shouldBe directionFlags.toSet().size
    }

    @Test
    fun `every type decodes back from its own bits`() {
        for (type in LibrarySort.types) {
            LibrarySort.Type.valueOf(type.flag) shouldBe type
        }
    }

    @Test
    fun `every direction decodes back from its own bits`() {
        for (direction in LibrarySort.directions) {
            LibrarySort.Direction.valueOf(direction.flag) shouldBe direction
        }
    }

    @Test
    fun `applying a sort replaces the sort bits and preserves unrelated bits`() {
        // Bits outside `LibrarySort.mask` belong to other preferences packed into the same Long.
        val unrelatedBits = 0b1000_0000_0000_0000L
        val base = unrelatedBits

        for (sort in allSorts) {
            val combined = base + sort
            combined and unrelatedBits shouldBe unrelatedBits
            combined.contains(sort) shouldBe true
            LibrarySort.valueOf(combined) shouldBe sort
        }
    }

    @Test
    fun `applying one sort over another replaces the previous sort entirely`() {
        for (first in allSorts) {
            for (second in allSorts) {
                val combined = first.flag + second
                LibrarySort.valueOf(combined) shouldBe second
                // Setting the same value twice is idempotent.
                (combined + second) shouldBe combined
            }
        }
    }

    @Test
    fun `a missing sort decodes to the default`() {
        LibrarySort.valueOf(null) shouldBe LibrarySort.default
        // The default itself is a fixed point of the encoding.
        LibrarySort.valueOf(LibrarySort.default.flag) shouldBe LibrarySort.default
    }

    @Test
    fun `an all-zero flag decodes to alphabetical descending, not to the default`() {
        // KNOWN ASYMMETRY (documented in ISSUES.md, not fixed here): Descending is encoded as
        // 0b00000000, so an all-zero flag is indistinguishable from "no sort stored". The
        // Ungrouped category that applyGrouping builds is created with `flags = 0`, so it decodes
        // to Descending, while a category created while the global sort is ascending stores
        // 0b01000000 and decodes to Ascending. Real rows can hold 0 too, so neither reading wins.
        // This test pins the current behaviour so that a future fix has to be deliberate.
        LibrarySort.valueOf(0L) shouldBe LibrarySort(LibrarySort.Type.Alphabetical, LibrarySort.Direction.Descending)
        LibrarySort.valueOf(0L) shouldNotBe LibrarySort.default

        val systemCategory = Category(id = 0L, name = "", order = -1L, flags = 0L, hidden = false)
        systemCategory.sort shouldBe LibrarySort(LibrarySort.Type.Alphabetical, LibrarySort.Direction.Descending)
    }

    @Test
    fun `decoding never throws on arbitrary flags`() {
        // Deterministic sweep; a fixed seed keeps failures reproducible.
        val random = java.util.Random(0x100_DA7A)
        repeat(2_000) {
            val decoded = LibrarySort.valueOf(random.nextLong())

            // Whatever the stored bits are, the result is a legal value that fits the mask ...
            LibrarySort.types.contains(decoded.type) shouldBe true
            LibrarySort.directions.contains(decoded.direction) shouldBe true
            decoded.flag and decoded.mask.inv() shouldBe 0L
            // ... and decoding it again is a no-op.
            LibrarySort.valueOf(decoded.flag) shouldBe decoded
        }
    }

    @Test
    fun `deserializing never throws on arbitrary strings`() {
        val random = java.util.Random(0x5EED)
        val alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ_,0123456789"

        repeat(2_000) {
            val length = random.nextInt(24)
            val candidate = buildString { repeat(length) { append(alphabet[random.nextInt(alphabet.length)]) } }
            // Must return something usable rather than propagating an exception.
            val decoded = LibrarySort.deserialize(candidate)
            LibrarySort.types.contains(decoded.type) shouldBe true
            LibrarySort.directions.contains(decoded.direction) shouldBe true
        }
    }

    @Test
    fun `every display mode round-trips through its serialized form`() {
        for (mode in LibraryDisplayMode.values) {
            LibraryDisplayMode.deserialize(mode.serialize()) shouldBe mode
            LibraryDisplayMode.Serializer.deserialize(LibraryDisplayMode.Serializer.serialize(mode)) shouldBe mode
        }
    }

    @Test
    fun `display mode serialized names are unique`() {
        val names = LibraryDisplayMode.values.map { it.serialize() }
        names.size shouldBe names.toSet().size
    }

    @Test
    fun `unknown display mode decodes to the default`() {
        LibraryDisplayMode.deserialize("") shouldBe LibraryDisplayMode.default
        LibraryDisplayMode.deserialize("NOT_A_MODE") shouldBe LibraryDisplayMode.default
    }

    @Test
    fun `a missing category falls back to the default sort`() {
        val noCategory: Category? = null
        noCategory.sort shouldBe LibrarySort.default
    }

    @Test
    fun `category sort decodes every sort from its stored flag`() {
        for (sort in allSorts) {
            val category = Category(id = 1L, name = "c", order = 0L, flags = sort.flag, hidden = false)
            category.sort shouldBe sort
        }
    }

    @Test
    fun `sorting is stable across a decode-encode cycle`() {
        // A round trip through storage must not silently change the ordering the user picked.
        for (sort in allSorts) {
            val stored = sort.flag
            val restored = LibrarySort.valueOf(stored)
            restored shouldBe sort
            restored.isAscending shouldBe sort.isAscending
            restored.type shouldBe sort.type
            restored.direction shouldBe sort.direction
        }
    }

    @Test
    fun `ascending is the only direction that reports as ascending`() {
        for (sort in allSorts) {
            sort.isAscending shouldBe (sort.direction == LibrarySort.Direction.Ascending)
            if (!sort.isAscending) sort.direction shouldNotBe LibrarySort.Direction.Ascending
        }
    }
}
