package io.cccc.companion.ui.i18n

import android.app.Activity
import android.app.LocaleManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.LocaleList
import androidx.annotation.StringRes
import io.cccc.companion.R
import java.util.Locale

/**
 * 支持的应用语言选项：跟随系统、英文、简体中文、日语。
 */
enum class AppLanguage(
    val storageTag: String,
    val languageTag: String?,
    @StringRes val labelRes: Int
) {
    SYSTEM("system", null, R.string.language_system),
    ENGLISH("en", "en", R.string.language_en),
    ZH_CN("zh-CN", "zh-CN", R.string.language_zh_cn),
    JAPANESE("ja", "ja", R.string.language_ja);

    fun toLocale(): Locale? = languageTag?.let { Locale.forLanguageTag(it) }

    companion object {
        fun fromStorageTag(raw: String?): AppLanguage {
            val normalized = raw?.trim()?.lowercase(Locale.ROOT) ?: return SYSTEM
            return when {
                normalized.isEmpty() || normalized == "system" -> SYSTEM
                normalized.startsWith("zh") -> ZH_CN
                normalized.startsWith("ja") -> JAPANESE
                normalized.startsWith("en") -> ENGLISH
                else -> SYSTEM
            }
        }

        fun fromLocaleTag(tag: String?): AppLanguage = fromStorageTag(tag)
    }
}

interface AppLanguageStore {
    fun load(): AppLanguage
    fun save(language: AppLanguage)
}

class SharedPreferencesAppLanguageStore(context: Context) : AppLanguageStore {
    private val prefs = context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)

    override fun load(): AppLanguage =
        AppLanguage.fromStorageTag(prefs.getString(KEY_LANGUAGE, AppLanguage.SYSTEM.storageTag))

    override fun save(language: AppLanguage) {
        // 同步 commit 确保紧随其后的 Activity.recreate() 立即读到新值
        prefs.edit().putString(KEY_LANGUAGE, language.storageTag).commit()
    }

    companion object {
        private const val PREF_NAME = "cccc_app_locale"
        private const val KEY_LANGUAGE = "app_language_v1"
    }
}

/**
 * 应用内语言切换控制器：
 * - Android 13+（API 33+）：对接系统 `LocaleManager.applicationLocales`，与系统 Per-App 语言设置双向同步；
 * - Android 8–12（API 26–32）：通过 `SharedPreferences` + `createConfigurationContext` 持久化并实时重建生效。
 */
object AppLocaleController {
    fun currentLanguage(context: Context): AppLanguage {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val localeManager = context.getSystemService(LocaleManager::class.java)
            val locales = localeManager?.applicationLocales
            if (locales != null && !locales.isEmpty) {
                return AppLanguage.fromLocaleTag(locales.get(0)?.toLanguageTag())
            }
            return AppLanguage.SYSTEM
        }
        return SharedPreferencesAppLanguageStore(context).load()
    }

    fun applyLanguage(activity: Activity, language: AppLanguage) {
        SharedPreferencesAppLanguageStore(activity.applicationContext).save(language)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val localeManager = activity.getSystemService(LocaleManager::class.java)
            if (localeManager != null) {
                localeManager.applicationLocales = if (language.languageTag == null) {
                    LocaleList.getEmptyLocaleList()
                } else {
                    LocaleList.forLanguageTags(language.languageTag)
                }
                return
            }
        }
        language.toLocale()?.let { Locale.setDefault(it) }
        activity.recreate()
    }

    /**
     * 为 Android 12 及以下版本的 Activity/Service/Widget 包装本地化 Context；
     * Android 13+ 由系统 `LocaleManager` 原生接管。
     */
    fun wrapContext(base: Context): Context {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return base
        }
        val language = SharedPreferencesAppLanguageStore(base).load()
        val locale = language.toLocale() ?: return base
        Locale.setDefault(locale)
        val config = Configuration(base.resources.configuration)
        config.setLocale(locale)
        return base.createConfigurationContext(config)
    }

    fun currentSpeechLocale(context: Context): Locale {
        return currentLanguage(context).toLocale() ?: Locale.getDefault()
    }
}
