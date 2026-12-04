package app.antimony.ui

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext

private val Slate = Color(0xFF3F5873)

/** Material You colours from the wallpaper on Android 12+, a calm blue-grey before that. */
@Composable
fun AntimonyTheme(content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT >= 31 -> if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        dark -> darkColorScheme(primary = Color(0xFFA8C8EC), secondary = Color(0xFFBBC7DB))
        else -> lightColorScheme(primary = Slate, secondary = Color(0xFF535F70))
    }
    MaterialTheme(colorScheme = colors, content = content)
}
