package app.kasic.android

import android.app.Activity
import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

// Kasic design tokens: "liner notes". Every colour and face the screens use comes from here.

class Palette(val bg: Color, val panel: Color, val rule: Color, val paper: Color, val dim: Color, val accent: Color, val dark: Boolean)

// Black and white only: the album covers are the only colour in the app. The "accent" is simply full ink.
val DarkPalette = Palette(Color(0xFF000000), Color(0xFF111111), Color(0xFF262626), Color(0xFFFFFFFF), Color(0xFF9E9E9E), Color(0xFFFFFFFF), true)
val LightPalette = Palette(Color(0xFFFFFFFF), Color(0xFFF2F2F2), Color(0xFFE3E3E3), Color(0xFF000000), Color(0xFF6B6B6B), Color(0xFF000000), false)

val LocalPalette = staticCompositionLocalOf { DarkPalette }

val Bg: Color @Composable @ReadOnlyComposable get() = LocalPalette.current.bg          // page background
val Panel: Color @Composable @ReadOnlyComposable get() = LocalPalette.current.panel    // the one raised surface (mini player, tab bar)
val Rule: Color @Composable @ReadOnlyComposable get() = LocalPalette.current.rule      // hairline dividers
val Paper: Color @Composable @ReadOnlyComposable get() = LocalPalette.current.paper    // main text
val Dim: Color @Composable @ReadOnlyComposable get() = LocalPalette.current.dim        // secondary text

// One grotesk for everything (sturdy at small sizes, still has character big); mono only for numbers.
@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun grotesk(w: Int) = Font(R.font.grotesk, FontWeight(w), variationSettings = FontVariation.Settings(FontVariation.weight(w)))
val Sans = FontFamily(grotesk(400), grotesk(500), grotesk(600), grotesk(700), grotesk(800))
val Mono = FontFamily(Font(R.font.plex_mono))

val Display: TextStyle @Composable get() = TextStyle(fontFamily = Sans, fontWeight = FontWeight.ExtraBold, fontSize = 30.sp, lineHeight = 33.sp, letterSpacing = (-0.8).sp, color = Paper)
val Masthead: TextStyle @Composable get() = TextStyle(fontFamily = Sans, fontWeight = FontWeight.ExtraBold, fontSize = 34.sp, lineHeight = 38.sp, letterSpacing = (-1).sp, color = Paper)
val Heading: TextStyle @Composable get() = TextStyle(fontFamily = Sans, fontWeight = FontWeight.Bold, fontSize = 20.sp, lineHeight = 25.sp, letterSpacing = (-0.2).sp, color = Paper)
val Numeral: TextStyle @Composable get() = TextStyle(fontFamily = Mono, fontSize = 13.sp, color = Dim)

/** System / Light / Dark, kept between launches. */
object ThemeSetting {
    val names = listOf("System", "Light", "Dark")
    var mode by mutableIntStateOf(0)
        private set
    private var prefs: android.content.SharedPreferences? = null

    fun init(context: Context) {
        prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
        mode = prefs!!.getInt("theme", 0)
    }

    fun set(m: Int) { mode = m; prefs?.edit()?.putInt("theme", m)?.apply() }
}

@Composable
fun KasicTheme(content: @Composable () -> Unit) {
    val dark = when (ThemeSetting.mode) { 1 -> false; 2 -> true; else -> isSystemInDarkTheme() }
    val p = if (dark) DarkPalette else LightPalette
    val colors = (if (dark) darkColorScheme() else lightColorScheme()).copy(
        primary = p.accent, onPrimary = p.bg, background = p.bg, onBackground = p.paper, surface = p.bg, onSurface = p.paper,
        surfaceContainer = p.panel, onSurfaceVariant = p.dim, outline = p.rule, outlineVariant = p.rule,
    )
    val base = Typography()
    val type = Typography(
        displayLarge = base.displayLarge.copy(fontFamily = Sans), displayMedium = base.displayMedium.copy(fontFamily = Sans), displaySmall = base.displaySmall.copy(fontFamily = Sans),
        headlineLarge = base.headlineLarge.copy(fontFamily = Sans), headlineMedium = base.headlineMedium.copy(fontFamily = Sans), headlineSmall = base.headlineSmall.copy(fontFamily = Sans),
        titleLarge = base.titleLarge.copy(fontFamily = Sans), titleMedium = base.titleMedium.copy(fontFamily = Sans), titleSmall = base.titleSmall.copy(fontFamily = Sans),
        bodyLarge = base.bodyLarge.copy(fontFamily = Sans), bodyMedium = base.bodyMedium.copy(fontFamily = Sans), bodySmall = base.bodySmall.copy(fontFamily = Sans),
        labelLarge = base.labelLarge.copy(fontFamily = Sans), labelMedium = base.labelMedium.copy(fontFamily = Sans), labelSmall = base.labelSmall.copy(fontFamily = Sans),
    )
    val view = LocalView.current
    if (!view.isInEditMode) SideEffect {
        val window = (view.context as Activity).window
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
        // before Android 15 the bars have a colour of their own: black icons on a black bar otherwise
        @Suppress("DEPRECATION") run { window.statusBarColor = p.bg.toArgb(); window.navigationBarColor = p.bg.toArgb() }
    }
    CompositionLocalProvider(LocalPalette provides p) { MaterialTheme(colorScheme = colors, typography = type, content = content) }
}
