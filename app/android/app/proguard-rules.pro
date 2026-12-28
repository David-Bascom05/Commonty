# Rust calls these through JNI by name (app/tauri/src/android.rs, app/authn, app/keystore)
-keep class org.commonty.app.Passkeys { public static *; }
-keep class org.commonty.app.Phone { public static *; }
-keep class org.commonty.app.MainActivity { *; }
-keep class org.commonty.app.PushServiceImpl { *; }
# its native method is found by its name (app/dictation/src/keyboard.rs)
-keep class org.commonty.app.Voice { *; }
