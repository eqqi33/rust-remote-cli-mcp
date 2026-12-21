package com.rustremote.desktop.ui.i18n

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class AppLanguageTest {
    @Test
    fun parsesLanguageCodesAndDefaultsToIndonesian() {
        assertEquals(AppLanguage.EN, AppLanguage.fromCode("en"))
        assertEquals(AppLanguage.EN, AppLanguage.fromCode("English"))
        assertEquals(AppLanguage.ID, AppLanguage.fromCode("id"))
        assertEquals(AppLanguage.ID, AppLanguage.fromCode(null))
        assertEquals(AppLanguage.ID, AppLanguage.fromCode("unknown"))
    }

    @Test
    fun englishAndIndonesianStringsAreDistinct() {
        val en = AppLanguage.EN.strings()
        val id = AppLanguage.ID.strings()
        assertNotEquals(en.connectButton, id.connectButton)
        assertNotEquals(en.addLaptopButton, id.addLaptopButton)
        assertNotEquals(en.enrolledOkTemplate("PC"), id.enrolledOkTemplate("PC"))
    }
}
