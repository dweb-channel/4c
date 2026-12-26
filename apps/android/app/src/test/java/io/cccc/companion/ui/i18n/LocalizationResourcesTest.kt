package io.cccc.companion.ui.i18n

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class LocalizationResourcesTest {

    private val placeholderRegex = Regex("""%\d+\$[ds]""")

    @Test
    fun allThreeLocaleStringResourcesHaveMatchingKeysAndPlaceholders() {
        val resRoot = locateResDir()
        val en = parseStringsXml(File(resRoot, "values/strings.xml"))
        val zh = parseStringsXml(File(resRoot, "values-zh-rCN/strings.xml"))
        val ja = parseStringsXml(File(resRoot, "values-ja/strings.xml"))

        assertTrue("English strings.xml should not be empty", en.isNotEmpty())
        assertEquals("zh-CN keys must match English default keys", en.keys, zh.keys)
        assertEquals("ja keys must match English default keys", en.keys, ja.keys)

        for ((key, enValue) in en) {
            val zhValue = zh.getValue(key)
            val jaValue = ja.getValue(key)
            assertFalse("Empty English value for $key", enValue.isBlank())
            assertFalse("Empty zh-CN value for $key", zhValue.isBlank())
            assertFalse("Empty ja value for $key", jaValue.isBlank())

            val enPlaceholders = extractPlaceholders(enValue)
            assertEquals("Placeholder mismatch in zh-CN for $key", enPlaceholders, extractPlaceholders(zhValue))
            assertEquals("Placeholder mismatch in ja for $key", enPlaceholders, extractPlaceholders(jaValue))
        }

        val localesConfig = File(resRoot, "xml/locales_config.xml").readText()
        assertTrue(localesConfig.contains("""android:name="en""""))
        assertTrue(localesConfig.contains("""android:name="zh-CN""""))
        assertTrue(localesConfig.contains("""android:name="ja""""))
    }

    @Test
    fun appLanguageTagParsingAndPreferenceStoreRoundTrip() {
        assertEquals(AppLanguage.SYSTEM, AppLanguage.fromStorageTag(null))
        assertEquals(AppLanguage.SYSTEM, AppLanguage.fromStorageTag(""))
        assertEquals(AppLanguage.SYSTEM, AppLanguage.fromStorageTag("system"))
        assertEquals(AppLanguage.SYSTEM, AppLanguage.fromStorageTag("fr-FR"))
        assertEquals(AppLanguage.ENGLISH, AppLanguage.fromLocaleTag("en-US"))
        assertEquals(AppLanguage.ZH_CN, AppLanguage.fromLocaleTag("zh-Hans-CN"))
        assertEquals(AppLanguage.JAPANESE, AppLanguage.fromLocaleTag("ja-JP"))
        assertNull(AppLanguage.SYSTEM.toLocale())
        assertEquals("zh", AppLanguage.ZH_CN.toLocale()?.language)
        assertEquals("ja", AppLanguage.JAPANESE.toLocale()?.language)

        var storedTag: String? = null
        val fakeStore = object : AppLanguageStore {
            override fun load(): AppLanguage = AppLanguage.fromStorageTag(storedTag)
            override fun save(language: AppLanguage) {
                storedTag = language.storageTag
            }
        }
        assertEquals(AppLanguage.SYSTEM, fakeStore.load())
        for (lang in AppLanguage.entries) {
            fakeStore.save(lang)
            assertEquals(lang, fakeStore.load())
        }
    }

    private fun extractPlaceholders(value: String): Set<String> =
        placeholderRegex.findAll(value).map { it.value }.toSet()

    private fun locateResDir(): File {
        val candidates = listOf(
            File("src/main/res"),
            File("app/src/main/res")
        )
        return candidates.firstOrNull { it.isDirectory }
            ?: error("Could not locate Android res directory from ${File(".").absolutePath}")
    }

    private fun parseStringsXml(file: File): Map<String, String> {
        assertTrue("Missing resource file: ${file.path}", file.isFile)
        val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file)
        val nodes = doc.getElementsByTagName("string")
        val map = linkedMapOf<String, String>()
        for (i in 0 until nodes.length) {
            val elem = nodes.item(i)
            val name = elem.attributes.getNamedItem("name").nodeValue
            val text = elem.textContent.orEmpty()
            assertFalse("Duplicate string key $name in ${file.path}", name in map)
            map[name] = text
        }
        return map
    }
}
