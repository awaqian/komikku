package tachiyomi.presentation.core.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Design tokens derived from https://ui.im0o.top/ (`UI Notes · im0o`)
 * and refined via the 9-pass unslop craft discipline:
 * - Tinted graphite dark ramp & warm archival paper light ramp
 * - Single warm brass/bronze accent reserved for primary actions & key counters
 * - Strict 4dp spacing scale, nested radii (6 / 8 / 12 / 999 dp), and tabular monospace numerals
 */
object Im0oTokens {

    object Dark {
        val Bg = Color(0xFF0D1117)
        val Bg2 = Color(0xFF121820)
        val Surface = Color(0xFF161D27)
        val SurfaceElevated = Color(0xFF1B2430)
        val SurfaceHighest = Color(0xFF222C3A)

        val TextPrimary = Color(0xFFDFE6EE)
        val TextSecondary = Color(0xFFA9B3C0)
        val TextMuted = Color(0xFF8D97A3)

        val Accent = Color(0xFFD7AC5D)
        val OnAccent = Color(0xFF161C24)
        val AccentSoft = Color(0x24D7AC5D)

        val Success = Color(0xFF74C388)
        val OnSuccess = Color(0xFF0B2212)
        val Warn = Color(0xFFE4A28D)
        val OnWarn = Color(0xFF3A1208)
        val Info = Color(0xFF60A5FA)

        val BorderFaint = Color(0xFF161C24)
        val Border = Color(0xFF1E2734)
        val BorderStrong = Color(0xFF2D3847)
    }

    object Light {
        val Bg = Color(0xFFF2F0ED)
        val Bg2 = Color(0xFFE8E6E2)
        val Surface = Color(0xFFFAF8F5)
        val SurfaceElevated = Color(0xFFFFFFFF)
        val SurfaceHighest = Color(0xFFEFECE7)

        val TextPrimary = Color(0xFF161C24)
        val TextSecondary = Color(0xFF4E5766)
        val TextMuted = Color(0xFF6C7584)

        val Accent = Color(0xFF6B4A00)
        val OnAccent = Color(0xFFFAF8F5)
        val AccentSoft = Color(0x1A6B4A00)

        val Success = Color(0xFF1D582C)
        val OnSuccess = Color(0xFFFAF8F5)
        val Warn = Color(0xFF80351E)
        val OnWarn = Color(0xFFFAF8F5)
        val Info = Color(0xFF2563EB)

        val BorderFaint = Color(0xFFE3DED6)
        val Border = Color(0xFFD8D3CB)
        val BorderStrong = Color(0xFFC5BFB6)
    }

    // 4dp spacing scale
    val Space1 = 4.dp
    val Space2 = 8.dp
    val Space3 = 12.dp
    val Space4 = 16.dp
    val Space5 = 20.dp
    val Space6 = 24.dp
    val Space8 = 32.dp

    // Nested radius scale
    val RadiusSm = 6.dp
    val RadiusMd = 8.dp
    val RadiusLg = 12.dp
    val RadiusPill = 999.dp

    val HairlineWidth = 1.dp

    // Motion constants (--duration-micro / quick / fast / medium & --ease-smooth-out)
    object Motion {
        const val MICRO_MS = 80
        const val QUICK_MS = 150
        const val FAST_MS = 240
        const val MEDIUM_MS = 320
        val SmoothOutEasing = CubicBezierEasing(0.32f, 0.72f, 0f, 1f)
    }

    val Shapes = Shapes(
        extraSmall = RoundedCornerShape(RadiusSm),
        small = RoundedCornerShape(RadiusMd),
        medium = RoundedCornerShape(RadiusLg),
        large = RoundedCornerShape(16.dp),
        extraLarge = RoundedCornerShape(20.dp),
    )

    val TabularMetaStyle = TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Medium,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontFeatureSettings = "tnum",
    )

    val Typography = Typography(
        headlineSmall = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.SemiBold,
            fontSize = 22.sp,
            lineHeight = 28.sp,
            letterSpacing = (-0.2).sp,
        ),
        titleLarge = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.SemiBold,
            fontSize = 18.sp,
            lineHeight = 24.sp,
            letterSpacing = 0.sp,
        ),
        titleMedium = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Medium,
            fontSize = 15.sp,
            lineHeight = 20.sp,
            letterSpacing = 0.sp,
        ),
        titleSmall = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Medium,
            fontSize = 13.sp,
            lineHeight = 18.sp,
            letterSpacing = 0.sp,
        ),
        bodyLarge = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Normal,
            fontSize = 15.sp,
            lineHeight = 22.sp,
            letterSpacing = 0.sp,
        ),
        bodyMedium = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Normal,
            fontSize = 14.sp,
            lineHeight = 20.sp,
            letterSpacing = 0.sp,
        ),
        bodySmall = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Normal,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            letterSpacing = 0.1.sp,
        ),
        labelLarge = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Medium,
            fontSize = 14.sp,
            lineHeight = 20.sp,
            letterSpacing = 0.sp,
        ),
        labelMedium = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Medium,
            fontSize = 12.sp,
            lineHeight = 16.sp,
            letterSpacing = 0.1.sp,
        ),
        labelSmall = TextStyle(
            fontFamily = FontFamily.SansSerif,
            fontWeight = FontWeight.Medium,
            fontSize = 11.sp,
            lineHeight = 14.sp,
            letterSpacing = 0.1.sp,
        ),
    )
}
