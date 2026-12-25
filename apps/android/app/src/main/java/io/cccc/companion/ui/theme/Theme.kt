package io.cccc.companion.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/**
 * 伴侣端专用语义色板：每种颜色均有明确功能含义，不做无意义装饰。
 */
@Immutable
data class CompanionSemanticColors(
    val approvalAccent: Color,
    val approvalContainer: Color,
    val replyAccent: Color,
    val replyContainer: Color,
    val errorAccent: Color,
    val errorContainer: Color,
    val doneAccent: Color,
    val doneContainer: Color,
    val onlineDot: Color,
    val offlineDot: Color,
    val revokedDot: Color
)

private val LightSemanticColors = CompanionSemanticColors(
    approvalAccent = Color(0xFFB45309),
    approvalContainer = Color(0xFFFEF3C7),
    replyAccent = Color(0xFF2563EB),
    replyContainer = Color(0xFFDBEAFE),
    errorAccent = Color(0xFFDC2626),
    errorContainer = Color(0xFFFEE2E2),
    doneAccent = Color(0xFF15803D),
    doneContainer = Color(0xFFDCFCE7),
    onlineDot = Color(0xFF16A34A),
    offlineDot = Color(0xFFD97706),
    revokedDot = Color(0xFFDC2626)
)

private val DarkSemanticColors = CompanionSemanticColors(
    approvalAccent = Color(0xFFFBBF24),
    approvalContainer = Color(0xFF3A2A10),
    replyAccent = Color(0xFF7AA2F7),
    replyContainer = Color(0xFF1B2844),
    errorAccent = Color(0xFFF87171),
    errorContainer = Color(0xFF3F1D21),
    doneAccent = Color(0xFF4ADE80),
    doneContainer = Color(0xFF143322),
    onlineDot = Color(0xFF4ADE80),
    offlineDot = Color(0xFFFBBF24),
    revokedDot = Color(0xFFF87171)
)

val LocalCompanionColors = staticCompositionLocalOf { LightSemanticColors }

private val FallbackLightColorScheme = lightColorScheme(
    primary = Color(0xFF2756C5),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFDCE6FF),
    onPrimaryContainer = Color(0xFF0A2463),
    secondary = Color(0xFF4D5970),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFE5EAF4),
    onSecondaryContainer = Color(0xFF1E2635),
    background = Color(0xFFF7F8FA),
    onBackground = Color(0xFF14171F),
    surface = Color(0xFFF7F8FA),
    onSurface = Color(0xFF14171F),
    surfaceVariant = Color(0xFFECEFF4),
    onSurfaceVariant = Color(0xFF525A6B),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF2F4F8),
    surfaceContainer = Color(0xFFEBEFF5),
    surfaceContainerHigh = Color(0xFFE3E8F0),
    outline = Color(0xFFD2D8E2),
    outlineVariant = Color(0xFFE3E7EF),
    error = Color(0xFFDC2626),
    onError = Color(0xFFFFFFFF)
)

private val FallbackDarkColorScheme = darkColorScheme(
    primary = Color(0xFF8AB0FF),
    onPrimary = Color(0xFF0C2254),
    primaryContainer = Color(0xFF1E3568),
    onPrimaryContainer = Color(0xFFDCE6FF),
    secondary = Color(0xFFB5C0D4),
    onSecondary = Color(0xFF202A3C),
    secondaryContainer = Color(0xFF2A3242),
    onSecondaryContainer = Color(0xFFE2E8F5),
    background = Color(0xFF101217),
    onBackground = Color(0xFFEBEEF5),
    surface = Color(0xFF101217),
    onSurface = Color(0xFFEBEEF5),
    surfaceVariant = Color(0xFF1E222B),
    onSurfaceVariant = Color(0xFF9AA3B5),
    surfaceContainerLowest = Color(0xFF14171E),
    surfaceContainerLow = Color(0xFF171B23),
    surfaceContainer = Color(0xFF1C212B),
    surfaceContainerHigh = Color(0xFF242A36),
    outline = Color(0xFF394152),
    outlineVariant = Color(0xFF262C38),
    error = Color(0xFFF87171),
    onError = Color(0xFF450A0A)
)

private val CompanionTypography = Typography(
    headlineSmall = TextStyle(
        fontSize = 22.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = (-0.2).sp
    ),
    titleMedium = TextStyle(
        fontSize = 16.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.SemiBold
    ),
    titleSmall = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Medium
    ),
    bodyLarge = TextStyle(
        fontSize = 15.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.Normal
    ),
    bodyMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Normal
    ),
    bodySmall = TextStyle(
        fontSize = 12.sp,
        lineHeight = 17.sp,
        fontWeight = FontWeight.Normal
    ),
    labelLarge = TextStyle(
        fontSize = 13.sp,
        lineHeight = 18.sp,
        fontWeight = FontWeight.Medium
    ),
    labelMedium = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.Medium
    ),
    labelSmall = TextStyle(
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.Medium
    )
)

@Composable
fun CcccCompanionTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = true,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val colorScheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        darkTheme -> FallbackDarkColorScheme
        else -> FallbackLightColorScheme
    }

    val semanticColors = if (darkTheme) DarkSemanticColors else LightSemanticColors

    CompositionLocalProvider(LocalCompanionColors provides semanticColors) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = CompanionTypography,
            content = content
        )
    }
}
