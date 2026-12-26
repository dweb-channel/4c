# CCCC Companion ProGuard rules
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod
-keep class io.cccc.companion.core.model.** { *; }

# UniFFI + JNA native bindings for crates/cccc-client-core
-keep class ai.cccc.clientcore.** { *; }
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-dontwarn java.awt.**
