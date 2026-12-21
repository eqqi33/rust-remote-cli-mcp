package com.rustremote.desktop.ui.theme

import androidx.compose.material3.darkColorScheme
import androidx.compose.ui.graphics.Color

val BgDark = Color(0xFF0B1018)
val CardDark = Color(0xFF141C28)
val BorderDark = Color(0xFF263449)
val AccentGreen = Color(0xFF22C55E)
val AccentSky = Color(0xFF38BDF8)
val AccentRed = Color(0xFFEF4444)

val AppColors = darkColorScheme(
    primary = AccentGreen,
    onPrimary = Color(0xFF052E16),
    background = BgDark,
    surface = CardDark,
    onBackground = Color(0xFFF1F5F9),
    onSurface = Color(0xFFF1F5F9),
)
