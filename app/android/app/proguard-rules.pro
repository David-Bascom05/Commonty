# Rust calls these through JNI by name (app/tauri/src/android.rs, app/authn, app/keystore)
-keep class org.commonty.app.Passkeys { public static *; }
-keep class org.commonty.app.Phone { public static *; }
-keep class org.commonty.app.Media { native <methods>; }
-keep class org.commonty.app.MainActivity { *; }
-keep class org.commonty.app.PushServiceImpl { *; }
# its natives are found by name (app/translate, mic.rs)
-keep class org.commonty.app.TranslateService { *; }
-keep class org.commonty.app.TranslateVoice { *; }
# and its own job asks Rust by name (app/photos, photos_job.rs)
-keep class org.commonty.app.PhotosJob { *; }
-keep class org.commonty.app.PhotosJob$* { *; }
