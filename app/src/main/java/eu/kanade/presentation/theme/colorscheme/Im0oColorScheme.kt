package eu.kanade.presentation.theme.colorscheme

import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import tachiyomi.presentation.core.theme.Im0oTokens

/**
 * ColorScheme built from https://ui.im0o.top/ design tokens.
 * Dark-first graphite & warm archival brass; neutral light paper mode.
 */
internal object Im0oColorScheme : BaseColorScheme() {

    override val darkScheme = darkColorScheme(
        primary = Im0oTokens.Dark.Accent,
        onPrimary = Im0oTokens.Dark.OnAccent,
        primaryContainer = Im0oTokens.Dark.SurfaceElevated,
        onPrimaryContainer = Im0oTokens.Dark.Accent,
        inversePrimary = Im0oTokens.Light.Accent,
        secondary = Im0oTokens.Dark.Accent,
        onSecondary = Im0oTokens.Dark.OnAccent,
        secondaryContainer = Im0oTokens.Dark.SurfaceElevated,
        onSecondaryContainer = Im0oTokens.Dark.TextPrimary,
        tertiary = Im0oTokens.Dark.Success,
        onTertiary = Im0oTokens.Dark.OnSuccess,
        tertiaryContainer = Im0oTokens.Dark.Surface,
        onTertiaryContainer = Im0oTokens.Dark.Success,
        background = Im0oTokens.Dark.Bg,
        onBackground = Im0oTokens.Dark.TextPrimary,
        surface = Im0oTokens.Dark.Bg,
        onSurface = Im0oTokens.Dark.TextPrimary,
        surfaceVariant = Im0oTokens.Dark.Surface,
        onSurfaceVariant = Im0oTokens.Dark.TextSecondary,
        surfaceTint = Im0oTokens.Dark.Accent,
        inverseSurface = Im0oTokens.Dark.TextPrimary,
        inverseOnSurface = Im0oTokens.Dark.Bg,
        error = Im0oTokens.Dark.Warn,
        onError = Im0oTokens.Dark.OnWarn,
        errorContainer = Im0oTokens.Dark.SurfaceElevated,
        onErrorContainer = Im0oTokens.Dark.Warn,
        outline = Im0oTokens.Dark.BorderStrong,
        outlineVariant = Im0oTokens.Dark.Border,
        surfaceContainerLowest = Im0oTokens.Dark.Bg,
        surfaceContainerLow = Im0oTokens.Dark.Bg2,
        surfaceContainer = Im0oTokens.Dark.Surface,
        surfaceContainerHigh = Im0oTokens.Dark.SurfaceElevated,
        surfaceContainerHighest = Im0oTokens.Dark.SurfaceHighest,
    )

    override val lightScheme = lightColorScheme(
        primary = Im0oTokens.Light.Accent,
        onPrimary = Im0oTokens.Light.OnAccent,
        primaryContainer = Im0oTokens.Light.Bg2,
        onPrimaryContainer = Im0oTokens.Light.Accent,
        inversePrimary = Im0oTokens.Dark.Accent,
        secondary = Im0oTokens.Light.Accent,
        onSecondary = Im0oTokens.Light.OnAccent,
        secondaryContainer = Im0oTokens.Light.Bg2,
        onSecondaryContainer = Im0oTokens.Light.TextPrimary,
        tertiary = Im0oTokens.Light.Success,
        onTertiary = Im0oTokens.Light.OnSuccess,
        tertiaryContainer = Im0oTokens.Light.Surface,
        onTertiaryContainer = Im0oTokens.Light.Success,
        background = Im0oTokens.Light.Bg,
        onBackground = Im0oTokens.Light.TextPrimary,
        surface = Im0oTokens.Light.Bg,
        onSurface = Im0oTokens.Light.TextPrimary,
        surfaceVariant = Im0oTokens.Light.Surface,
        onSurfaceVariant = Im0oTokens.Light.TextSecondary,
        surfaceTint = Im0oTokens.Light.Accent,
        inverseSurface = Im0oTokens.Light.TextPrimary,
        inverseOnSurface = Im0oTokens.Light.Bg,
        error = Im0oTokens.Light.Warn,
        onError = Im0oTokens.Light.OnWarn,
        errorContainer = Im0oTokens.Light.SurfaceElevated,
        onErrorContainer = Im0oTokens.Light.Warn,
        outline = Im0oTokens.Light.BorderStrong,
        outlineVariant = Im0oTokens.Light.Border,
        surfaceContainerLowest = Im0oTokens.Light.SurfaceElevated,
        surfaceContainerLow = Im0oTokens.Light.Surface,
        surfaceContainer = Im0oTokens.Light.Bg2,
        surfaceContainerHigh = Im0oTokens.Light.SurfaceHighest,
        surfaceContainerHighest = Im0oTokens.Light.Border,
    )
}
