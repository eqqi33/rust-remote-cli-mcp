package com.rustremote.desktop.ui.i18n

import androidx.compose.runtime.staticCompositionLocalOf

enum class AppLanguage(val code: String, val shortLabel: String) {
    ID("id", "ID"),
    EN("en", "EN");

    fun strings(): AppStrings = when (this) {
        ID -> StringsId
        EN -> StringsEn
    }

    companion object {
        fun fromCode(raw: String?): AppLanguage = when (raw?.trim()?.lowercase()) {
            "en", "english" -> EN
            else -> ID
        }
    }
}

val LocalStrings = staticCompositionLocalOf<AppStrings> { StringsId }
