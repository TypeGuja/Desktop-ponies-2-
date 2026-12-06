# Desktop Ponies for Android — Rust

The Android app has no project Java source. Android launches the Rust library through its built-in `NativeActivity`; Rust handles the UI, pony simulation, asset copying, GIF decoding, and overlay updates through JNI calls to Android's `WindowManager` and `ImageView` APIs.

This Java-free build does not use a foreground service. Android may pause or stop the app while it is in the background, which can stop the overlays. Overlay ponies are display-only and do not support dragging or tapping in this build.

The app loads behaviors from `pony.ini` and packages the collection from `../Ponies`. Android does not expose the Windows desktop, mouse cursor, or other application windows. Sound, speech bubbles, effect overlays, and houses are not rendered yet.

## Build

Install Android SDK Platform 35, Build Tools 35.0.0, and NDK 30.0.16248370. ARMv7 uses Ubuntu under WSL with the Rust `armv7-linux-androideabi` target and Linux NDK at `/opt/android-ndk/30.0.16248370`. From PowerShell run:

```powershell
cd android
./gradlew.bat assembleDebug
```

APK files are written to `app/build/outputs/apk/debug/`. Android 8 (API 26) or newer is required for overlay windows.
