#[path = "../../../src_rust/math.rs"]
mod math;
#[path = "../../../src_rust/ini.rs"]
mod ini;
#[path = "../../../src_rust/model.rs"]
mod model;
#[path = "../../../src_rust/loader.rs"]
mod loader;
#[path = "../../../src_rust/sim.rs"]
mod sim;

use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue};
use jni::sys::{jint, jlong};
use jni::JNIEnv;
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, RgbaImage};
use math::RectI;
use sim::{Context, PonyId, World};
use std::collections::HashMap;
use std::io::BufReader;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

slint::include_modules!();
include!(concat!(env!("OUT_DIR"), "/pony_names.rs"));

struct AndroidWorld {
    world: World,
    scale: f32,
    activity: GlobalRef,
    windows: GlobalRef,
    started_at: Instant,
    pony_ids: Vec<PonyId>,
    pony_roots: HashMap<PonyId, PathBuf>,
    animations: HashMap<PathBuf, Vec<(RgbaImage, u32)>>,
    overlays: HashMap<PonyId, OverlayWindow>,
}

struct OverlayWindow {
    view: GlobalRef,
    params: GlobalRef,
    path: String,
    frame: usize,
}

fn str_from_java(env: &mut JNIEnv, value: &JString) -> Option<String> {
    env.get_string(value).ok().map(|s| s.into())
}

fn copy_asset_tree(
    env: &mut JNIEnv<'_>,
    assets: &JObject<'_>,
    asset_path: &str,
    destination: &Path,
    depth: usize,
) -> Result<(), String> {
    if depth > 8 { return Err("Asset folder nesting is too deep".into()); }
    let path_string = env.new_string(asset_path).map_err(|e| e.to_string())?;
    let path_object = JObject::from(path_string);
    let children_object = env.call_method(
        assets, "list", "(Ljava/lang/String;)[Ljava/lang/String;", &[JValue::Object(&path_object)],
    ).and_then(|v| v.l()).map_err(|e| e.to_string())?;
    let children = JObjectArray::from(children_object);
    let count = env.get_array_length(&children).map_err(|e| e.to_string())?;
    if count > 0 {
        std::fs::create_dir_all(destination).map_err(|e| e.to_string())?;
        for index in 0..count {
            let child = env.get_object_array_element(&children, index).map_err(|e| e.to_string())?;
            let child_string = unsafe { JString::from_raw(child.into_raw()) };
            let child_name = str_from_java(env, &child_string).ok_or("Invalid asset name")?;
            env.delete_local_ref(child_string).ok();
            let child_path = format!("{asset_path}/{child_name}");
            copy_asset_tree(env, assets, &child_path, &destination.join(child_name), depth + 1)?;
        }
        env.delete_local_ref(children).ok();
        return Ok(());
    }
    env.delete_local_ref(children).ok();

    if let Some(parent) = destination.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    let asset_string = env.new_string(asset_path).map_err(|e| e.to_string())?;
    let asset_object = JObject::from(asset_string);
    let stream = env.call_method(
        assets, "open", "(Ljava/lang/String;)Ljava/io/InputStream;", &[JValue::Object(&asset_object)],
    ).and_then(|v| v.l()).map_err(|e| e.to_string())?;
    let mut output = std::fs::File::create(destination).map_err(|e| e.to_string())?;
    let buffer = env.new_byte_array(16 * 1024).map_err(|e| e.to_string())?;
    loop {
        let read = env.call_method(&stream, "read", "([B)I", &[JValue::Object(&buffer)])
            .and_then(|v| v.i()).map_err(|e| e.to_string())?;
        if read <= 0 { break; }
        let mut bytes = vec![0_i8; read as usize];
        env.get_byte_array_region(&buffer, 0, &mut bytes).map_err(|e| e.to_string())?;
        output.write_all(&bytes.iter().map(|byte| *byte as u8).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    }
    env.call_method(&stream, "close", "()V", &[]).ok();
    env.delete_local_ref(stream).ok();
    env.delete_local_ref(buffer).ok();
    Ok(())
}

fn add_pony_from_assets(
    env: &mut JNIEnv<'_>,
    state: &mut AndroidWorld,
    service: &JObject<'_>,
    folder: &str,
) -> Result<PonyId, String> {
    if Path::new(folder).components().count() != 1 || folder == "." || folder == ".." {
        return Err("Invalid pony folder".into());
    }
    if state.pony_ids.len() >= 8 { return Err("The 8-pony limit is reached".into()); }
    let files_dir = env.call_method(service, "getFilesDir", "()Ljava/io/File;", &[])
        .and_then(|v| v.l()).map_err(|e| e.to_string())?;
    let root_value = env.call_method(&files_dir, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .and_then(|v| v.l()).map_err(|e| e.to_string())?;
    let root_string = JString::from(root_value);
    let root = str_from_java(env, &root_string).ok_or("Could not read app files path")?;
    let root_path = Path::new(&root).join("Ponies");
    let assets = env.call_method(service, "getAssets", "()Landroid/content/res/AssetManager;", &[])
        .and_then(|v| v.l()).map_err(|e| e.to_string())?;
    copy_asset_tree(env, &assets, folder, &root_path.join(folder), 0)?;
    let base = loader::load_pony_base(&root_path, folder, true).ok_or("Could not load pony.ini behaviors")?;
    state.world.ctx.cursor = (i32::MIN, i32::MIN);
    let id = state.world.add_pony(Rc::new(base));
    state.pony_ids.push(id);
    state.pony_roots.insert(id, root_path.join(folder));
    Ok(id)
}

fn make_android_world(
    env: &mut JNIEnv<'_>, activity: &JObject<'_>, width: jint, height: jint, multiplier: f32,
) -> jni::errors::Result<AndroidWorld> {
    let service_name = env.new_string("window")?;
    let windows_object = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&JObject::from(service_name))])?.l()?;
    let windows = env.new_global_ref(windows_object)?;
    let mut ctx = Context::new(RectI::new(0, 0, width.max(1), height.max(1)));
    let scale = (0.6 * multiplier.clamp(0.5, 2.0)).clamp(0.2, 1.2);
    ctx.scale_factor = scale;
    ctx.cursor_avoidance_enabled = false;
    ctx.window_avoidance_enabled = false;
    ctx.pony_avoidance_enabled = true;
    Ok(AndroidWorld {
        world: World::new(ctx, None),
        scale,
        activity: env.new_global_ref(activity)?,
        windows,
        started_at: Instant::now(),
        pony_ids: Vec::new(),
        pony_roots: HashMap::new(),
        animations: HashMap::new(),
        overlays: HashMap::new(),
    })
}

fn image_pixels<'local>(env: &mut JNIEnv<'local>, image: &RgbaImage) -> jni::errors::Result<JObject<'local>> {
    let mut values = Vec::with_capacity(image.width() as usize * image.height() as usize + 2);
    values.push(image.width() as jint);
    values.push(image.height() as jint);
    values.extend(image.pixels().map(|p| {
        ((p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32) as jint
    }));
    let array = env.new_int_array(values.len() as i32)?;
    env.set_int_array_region(&array, 0, &values)?;
    Ok(JObject::from(array))
}

fn bitmap_from_pixels<'local>(env: &mut JNIEnv<'local>, pixels: &JObject<'local>) -> jni::errors::Result<JObject<'local>> {
    let array = unsafe { jni::objects::JIntArray::from_raw(pixels.as_raw()) };
    let mut dimensions = [0_i32; 2];
    env.get_int_array_region(&array, 0, &mut dimensions)?;
    let config = env.get_static_field("android/graphics/Bitmap$Config", "ARGB_8888", "Landroid/graphics/Bitmap$Config;")?.l()?;
    env.call_static_method(
        "android/graphics/Bitmap", "createBitmap", "([IIIIILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;",
        &[JValue::Object(pixels), JValue::Int(2), JValue::Int(dimensions[0]), JValue::Int(dimensions[0]), JValue::Int(dimensions[1]), JValue::Object(&config)],
    )?.l()
}

fn update_overlay<'local>(
    env: &mut JNIEnv<'local>, state: &mut AndroidWorld, id: PonyId,
    x: jint, y: jint, width: jint, height: jint, path: &str, frame_index: usize, pixels: Option<&JObject<'local>>,
) -> jni::errors::Result<()> {
    if !state.overlays.contains_key(&id) {
        let view = env.new_object("android/widget/ImageView", "(Landroid/content/Context;)V", &[JValue::Object(state.activity.as_obj())])?;
        let params = env.new_object(
            "android/view/WindowManager$LayoutParams", "(IIIII)V",
            &[JValue::Int(width), JValue::Int(height), JValue::Int(2038), JValue::Int(0x38), JValue::Int(-3)],
        )?;
        env.set_field(&params, "gravity", "I", JValue::Int(0x33))?;
        let view_ref = env.new_global_ref(view)?;
        let params_ref = env.new_global_ref(params)?;
        env.call_method(state.windows.as_obj(), "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(view_ref.as_obj()), JValue::Object(params_ref.as_obj())])?;
        state.overlays.insert(id, OverlayWindow { view: view_ref, params: params_ref, path: String::new(), frame: usize::MAX });
    }
    let overlay = state.overlays.get_mut(&id).unwrap();
    if let Some(pixels) = pixels {
        let bitmap = bitmap_from_pixels(env, pixels)?;
        env.call_method(overlay.view.as_obj(), "setImageBitmap", "(Landroid/graphics/Bitmap;)V", &[JValue::Object(&bitmap)])?;
        overlay.path = path.to_owned();
        overlay.frame = frame_index;
    }
    env.set_field(overlay.params.as_obj(), "x", "I", JValue::Int(x))?;
    env.set_field(overlay.params.as_obj(), "y", "I", JValue::Int(y))?;
    env.set_field(overlay.params.as_obj(), "width", "I", JValue::Int(width))?;
    env.set_field(overlay.params.as_obj(), "height", "I", JValue::Int(height))?;
    env.call_method(state.windows.as_obj(), "updateViewLayout", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(overlay.view.as_obj()), JValue::Object(overlay.params.as_obj())])?;
    Ok(())
}

fn render_world(env: &mut JNIEnv<'_>, state: &mut AndroidWorld, now_ms: jlong) {
    state.world.update(now_ms.max(0) as f64);
    let mut snapshots = Vec::with_capacity(state.pony_ids.len());
    for id in state.pony_ids.iter().copied() {
        if let Some(pony) = state.world.pony(id) {
            let image = pony.current_image();
            let size = image.size_v() * state.scale;
            let center = image.center() * state.scale;
            let location = pony.location() + pony.render_offset(now_ms.max(0) as f64, state.world.ctx.time_factor);
            snapshots.push((id, (location.x-center.x).round() as jint, (location.y-center.y).round() as jint,
                size.x.max(1.0).round() as jint, size.y.max(1.0).round() as jint,
                pony.image_time_index().max(0.0) as jlong, pony.prevent_animation_loop(), image.file_name()));
        }
    }
    for (id, x, y, width, height, elapsed, no_loop, filename) in snapshots {
        let frame_index = animation_for(state, id).map(|frames| animation_index(frames, elapsed, no_loop)).unwrap_or(0);
        let changed = state.overlays.get(&id).is_none_or(|view| view.path != filename || view.frame != frame_index);
        let pixels = if changed {
            animation_for(state, id).and_then(|frames| frames.get(frame_index).map(|(image, _)| image.clone()))
                .and_then(|image| image_pixels(env, &image).ok())
        } else { None };
        if let Err(_) = update_overlay(env, state, id, x, y, width, height, &filename, frame_index, pixels.as_ref()) {
            if env.exception_check().unwrap_or(false) { let _ = env.exception_clear(); }
        }
    }
}

fn remove_all_overlays(env: &mut JNIEnv<'_>, state: &mut AndroidWorld) {
    for (_, overlay) in state.overlays.drain() {
        if env.call_method(state.windows.as_obj(), "removeView", "(Landroid/view/View;)V", &[JValue::Object(overlay.view.as_obj())]).is_err() {
            let _ = env.exception_clear();
        }
    }
}

fn animation_for(state: &mut AndroidWorld, pony_id: PonyId) -> Option<&Vec<(RgbaImage, u32)>> {
    let pony = state.world.pony(pony_id)?;
    let filename = pony.current_image().file_name();
    let path = state.pony_roots.get(&pony_id)?.join(filename);
    if !state.animations.contains_key(&path) {
        let file = std::fs::File::open(&path).ok()?;
        let frames = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gif")) {
            GifDecoder::new(BufReader::new(file)).ok()?.into_frames().collect_frames().ok()?
        } else {
            let image = image::open(&path).ok()?.into_rgba8();
            vec![image::Frame::new(image)]
        };
        if frames.is_empty() { return None; }
        let decoded = frames.into_iter().map(|frame| {
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let delay = if denominator == 0 { 100 } else {
                numerator.saturating_add(denominator - 1).checked_div(denominator).unwrap_or(100).max(10)
            };
            let image = frame.into_buffer();
            let longest = image.width().max(image.height());
            let image = if longest > 300 {
                let width = (image.width() as u64 * 300 / longest as u64).max(1) as u32;
                let height = (image.height() as u64 * 300 / longest as u64).max(1) as u32;
                image::imageops::resize(&image, width, height, image::imageops::FilterType::Lanczos3)
            } else { image };
            (image, delay)
        }).collect();
        state.animations.insert(path.clone(), decoded);
    }
    state.animations.get(&path)
}

fn animation_index(frames: &[(RgbaImage, u32)], elapsed_ms: jlong, no_loop: bool) -> usize {
    if frames.len() <= 1 { return 0; }
    let total: u64 = frames.iter().map(|(_, delay)| *delay as u64).sum();
    if total == 0 { return 0; }
    let elapsed = elapsed_ms.max(0) as u64;
    let cursor = if no_loop { elapsed.min(total - 1) } else { elapsed % total };
    let mut passed = 0;
    for (index, (_, delay)) in frames.iter().enumerate() {
        passed += *delay as u64;
        if cursor < passed { return index; }
    }
    frames.len() - 1
}

#[cfg(target_os = "android")]
fn run_on_java_main_thread<F>(app: slint::android::AndroidApp, callback: F)
where
    F: FnOnce(&mut JNIEnv<'_>, jni::objects::JObject<'_>) -> jni::errors::Result<()> + Send + 'static,
{
    let app_for_callback = app.clone();
    app.run_on_java_main_thread(Box::new(move || {
        let vm_ptr = app_for_callback.vm_as_ptr().cast::<jni::sys::JavaVM>();
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_ptr) }) else { return; };
        let Ok(mut env) = vm.attach_current_thread() else { return; };
        let _ = (|| {
            let activity = unsafe {
                jni::objects::JObject::from_raw(app_for_callback.activity_as_ptr().cast())
            };
            callback(&mut env, activity)
        })();
    }));
}

#[cfg(target_os = "android")]
fn saved_scale(app: &slint::android::AndroidApp) -> f32 {
    use jni::objects::{JObject, JValue};
    use std::sync::mpsc;
    use std::time::Duration;

    let (sender, receiver) = mpsc::channel();
    run_on_java_main_thread(app.clone(), move |env, activity| {
        let name = env.new_string("pony_settings")?;
        let name_object: JObject = name.into();
        let prefs = env.call_method(
            &activity,
            "getSharedPreferences",
            "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
            &[JValue::Object(&name_object), JValue::Int(0)],
        )?.l()?;
        let key = env.new_string("scale_percent")?;
        let key_object: JObject = key.into();
        let percent = env.call_method(
            &prefs,
            "getInt",
            "(Ljava/lang/String;I)I",
            &[JValue::Object(&key_object), JValue::Int(100)],
        )?.i()?.clamp(50, 200);
        let _ = sender.send(percent as f32 / 100.0);
        Ok(())
    });
    receiver.recv_timeout(Duration::from_secs(2)).unwrap_or(1.0)
}

#[cfg(target_os = "android")]
fn show_overlay_permission_screen(
    env: &mut JNIEnv<'_>,
    activity: &jni::objects::JObject<'_>,
) -> jni::errors::Result<()> {
    use jni::objects::{JObject, JValue};
    let action = env.new_string("android.settings.action.MANAGE_OVERLAY_PERMISSION")?;
    let action_object: JObject = action.into();
    let intent = env.new_object(
        "android/content/Intent",
        "(Ljava/lang/String;)V",
        &[JValue::Object(&action_object)],
    )?;
    let package = env.call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
    let package_string = jni::objects::JString::from(package);
    let package_text = env.get_string(&package_string)?.to_string_lossy().into_owned();
    let uri_text = env.new_string(format!("package:{package_text}"))?;
    let uri_object: JObject = uri_text.into();
    let uri = env.call_static_method(
        "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;",
        &[JValue::Object(&uri_object)],
    )?.l()?;
    env.call_method(&intent, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::Object(&uri)])?;
    env.call_method(activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])?;
    Ok(())
}

#[cfg(target_os = "android")]
fn request_overlay_permission(app: slint::android::AndroidApp) {
    use jni::objects::JValue;
    run_on_java_main_thread(app, move |env, activity| {
        let allowed = env.call_static_method(
            "android/provider/Settings", "canDrawOverlays", "(Landroid/content/Context;)Z",
            &[JValue::Object(&activity)],
        )?.z()?;
        if !allowed { show_overlay_permission_screen(env, &activity)?; }
        Ok(())
    });
}

#[cfg(target_os = "android")]
fn display_size(app: &slint::android::AndroidApp) -> (i32, i32) {
    use jni::objects::{JObject, JValue};
    use std::sync::mpsc;
    use std::time::Duration;
    let (sender, receiver) = mpsc::channel();
    run_on_java_main_thread(app.clone(), move |env, activity| {
        let manager_name = env.new_string("window")?;
        let manager = env.call_method(&activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&JObject::from(manager_name))])?.l()?;
        let display = env.call_method(&manager, "getDefaultDisplay", "()Landroid/view/Display;", &[])?.l()?;
        let metrics = env.new_object("android/util/DisplayMetrics", "()V", &[])?;
        env.call_method(&display, "getRealMetrics", "(Landroid/util/DisplayMetrics;)V", &[JValue::Object(&metrics)])?;
        let width = env.get_field(&metrics, "widthPixels", "I")?.i()?;
        let height = env.get_field(&metrics, "heightPixels", "I")?.i()?;
        let _ = sender.send((width, height));
        Ok(())
    });
    receiver.recv_timeout(Duration::from_secs(2)).unwrap_or((720, 1280))
}

#[cfg(target_os = "android")]
fn create_world(app: &slint::android::AndroidApp, width: i32, height: i32, multiplier: f32) -> usize {
    use std::sync::mpsc;
    use std::time::Duration;
    let (sender, receiver) = mpsc::channel();
    run_on_java_main_thread(app.clone(), move |env, activity| {
        let pointer = make_android_world(env, &activity, width, height, multiplier)
            .map(|world| Box::into_raw(Box::new(world)) as usize).unwrap_or(0);
        let _ = sender.send(pointer);
        Ok(())
    });
    receiver.recv_timeout(Duration::from_secs(2)).unwrap_or(0)
}

#[cfg(target_os = "android")]
fn show_toast(env: &mut JNIEnv<'_>, activity: &JObject<'_>, message: &str) {
    if let Ok(text) = env.new_string(message) {
        let text_object = JObject::from(text);
        if let Ok(toast) = env.call_static_method("android/widget/Toast", "makeText", "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;", &[JValue::Object(activity), JValue::Object(&text_object), JValue::Int(1)]).and_then(|v| v.l()) {
            let _ = env.call_method(&toast, "show", "()V", &[]);
        }
    }
}

#[cfg(target_os = "android")]
fn persist_scale(env: &mut JNIEnv<'_>, activity: &JObject<'_>, multiplier: f32) -> jni::errors::Result<()> {
    use jni::objects::JObject;
    let name = env.new_string("pony_settings")?;
    let prefs = env.call_method(activity, "getSharedPreferences", "(Ljava/lang/String;I)Landroid/content/SharedPreferences;", &[JValue::Object(&JObject::from(name)), JValue::Int(0)])?.l()?;
    let editor = env.call_method(&prefs, "edit", "()Landroid/content/SharedPreferences$Editor;", &[])?.l()?;
    let key = env.new_string("scale_percent")?;
    env.call_method(&editor, "putInt", "(Ljava/lang/String;I)Landroid/content/SharedPreferences$Editor;", &[JValue::Object(&JObject::from(key)), JValue::Int((multiplier.clamp(0.5, 2.0) * 100.0).round() as i32)])?;
    env.call_method(&editor, "apply", "()V", &[])?;
    Ok(())
}

#[cfg(target_os = "android")]
fn add_pony(app: slint::android::AndroidApp, handle: usize, folder: String, multiplier: f32) {
    run_on_java_main_thread(app, move |env, activity| {
        let allowed = env.call_static_method("android/provider/Settings", "canDrawOverlays", "(Landroid/content/Context;)Z", &[JValue::Object(&activity)])?.z()?;
        if !allowed { show_overlay_permission_screen(env, &activity)?; return Ok(()); }
        persist_scale(env, &activity, multiplier)?;
        let state = unsafe { &mut *(handle as *mut AndroidWorld) };
        state.scale = (0.6 * multiplier.clamp(0.5, 2.0)).clamp(0.2, 1.2);
        state.world.ctx.scale_factor = state.scale;
        match add_pony_from_assets(env, state, &activity, &folder) {
            Ok(_) => render_world(env, state, state.started_at.elapsed().as_millis() as jlong),
            Err(message) => show_toast(env, &activity, &message),
        }
        Ok(())
    });
}

#[cfg(target_os = "android")]
fn apply_scale(app: slint::android::AndroidApp, handle: usize, multiplier: f32) {
    run_on_java_main_thread(app, move |env, activity| {
        persist_scale(env, &activity, multiplier)?;
        let state = unsafe { &mut *(handle as *mut AndroidWorld) };
        state.scale = (0.6 * multiplier.clamp(0.5, 2.0)).clamp(0.2, 1.2);
        state.world.ctx.scale_factor = state.scale;
        render_world(env, state, state.started_at.elapsed().as_millis() as jlong);
        Ok(())
    });
}

#[cfg(target_os = "android")]
fn remove_all_ponies(app: slint::android::AndroidApp, handle: usize) {
    run_on_java_main_thread(app, move |env, _activity| {
        let state = unsafe { &mut *(handle as *mut AndroidWorld) };
        for id in state.pony_ids.drain(..) { state.world.remove_pony(id); }
        state.pony_roots.clear();
        state.animations.clear();
        remove_all_overlays(env, state);
        Ok(())
    });
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    if let Err(error) = slint::android::init(app.clone()) {
        eprintln!("Slint Android initialization failed: {error}");
        return;
    }
    let window = match MainWindow::new() {
        Ok(window) => window,
        Err(error) => {
            eprintln!("Could not create the Rust Android window: {error}");
            return;
        }
    };
    let options = PONY_NAMES.iter().map(|name| slint::SharedString::from(*name)).collect::<Vec<_>>();
    if options.is_empty() {
        window.set_status_text("No pony folders with pony.ini were found.".into());
    }
    window.set_pony_options(slint::ModelRc::new(slint::VecModel::from(options)));
    let multiplier = saved_scale(&app);
    window.set_size_multiplier(multiplier);
    let (screen_width, screen_height) = display_size(&app);
    let state_handle = create_world(&app, screen_width, screen_height, multiplier);
    if state_handle == 0 {
        window.set_status_text("Could not initialize Android overlay support.".into());
    }

    let add_app = app.clone();
    let add_handle = state_handle;
    window.on_add_pony(move |folder, scale| {
        add_pony(add_app.clone(), add_handle, folder.to_string(), scale);
    });
    let scale_app = app.clone();
    let scale_handle = state_handle;
    window.on_apply_size(move |scale| {
        apply_scale(scale_app.clone(), scale_handle, scale);
    });
    let permission_app = app.clone();
    window.on_request_overlay_permission(move || request_overlay_permission(permission_app.clone()));
    let stop_app = app.clone();
    let stop_handle = state_handle;
    window.on_remove_all(move || remove_all_ponies(stop_app.clone(), stop_handle));

    let tick_app = app.clone();
    let tick_handle = state_handle;
    let mut timer = slint::Timer::default();
    if state_handle != 0 {
        timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(33), move || {
            run_on_java_main_thread(tick_app.clone(), move |env, _activity| {
                let state = unsafe { &mut *(tick_handle as *mut AndroidWorld) };
                render_world(env, state, state.started_at.elapsed().as_millis() as jlong);
                Ok(())
            });
        });
    }

    if let Err(error) = window.run() {
        eprintln!("Rust Android UI stopped with an error: {error}");
    }
    timer.stop();
    if state_handle != 0 {
        let cleanup_app = app.clone();
        run_on_java_main_thread(cleanup_app, move |env, _activity| {
            let mut state = unsafe { Box::from_raw(state_handle as *mut AndroidWorld) };
            remove_all_overlays(env, &mut state);
            Ok(())
        });
    }
}
