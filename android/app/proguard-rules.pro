# The JNI entry point is looked up by name from the Rust library.
-keep class app.antimony.Native { *; }
# youtubedl-android loads its bundled tools by name and maps JSON with Jackson.
-keep class com.yausername.** { *; }
-keep class com.fasterxml.jackson.** { *; }
-dontwarn com.fasterxml.jackson.**
-dontwarn java.beans.**
-dontwarn org.w3c.dom.bootstrap.**
