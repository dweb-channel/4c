# CCCC Companion ProGuard / R8 rules
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod
-keep class io.cccc.companion.core.model.** { *; }
-keepclassmembers class io.cccc.companion.core.model.** {
    *** Companion;
    *** serializer();
}

# UniFFI + JNA native bindings for crates/cccc-client-core
-keep class ai.cccc.clientcore.** { *; }
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
    public <init>(...);
}

# Jetpack Glance widget entrypoints
-keep class io.cccc.companion.nativecap.widget.** { *; }

# Suppress optional desktop/JVM warnings pulled in by JNA / OkHttp
-dontwarn java.awt.**
-dontwarn javax.naming.**
-dontwarn org.bouncycastle.**
-dontwarn org.conscrypt.**
-dontwarn org.openjsse.**
