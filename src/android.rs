//! What only Android can do, by asking `MainActivity` over JNI: speech, vibration, the notch, the
//! keyboard, the clipboard, sharing, leaving the app. Plus where the app's files live.

use android_activity::AndroidApp;
use jni::objects::{JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::path::PathBuf;
use std::sync::OnceLock;

struct Ctx {
    vm: JavaVM,
    activity: jni::objects::GlobalRef,
    dir: Option<PathBuf>,
}
static CTX: OnceLock<Ctx> = OnceLock::new();

pub fn init(app: &AndroidApp) {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.expect("java vm");
    let activity = {
        let mut env = vm.attach_current_thread().expect("attach");
        let a = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
        env.new_global_ref(a).expect("activity")
    };
    let _ = CTX.set(Ctx { vm, activity, dir: app.internal_data_path() });
}

/// Run something against the activity. A Java exception is logged and costs that one call, not the game.
fn with<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let c = CTX.get()?;
    let mut env = c.vm.attach_current_thread_permanently().ok()?;
    match f(&mut env, c.activity.as_obj()) {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("java call failed: {e}");
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            None
        }
    }
}
fn text(env: &mut JNIEnv, o: JObject) -> jni::errors::Result<Option<String>> {
    if o.is_null() {
        return Ok(None);
    }
    let s = JString::from(o);
    let t: String = env.get_string(&s)?.into();
    Ok(Some(t))
}

pub fn data_dir() -> Option<PathBuf> {
    CTX.get()?.dir.clone()
}

pub fn speak(t: &str, lang: &str, pitch: f32, rate: f32, vol: f32) {
    with(|env, a| {
        let (t, lang) = (JObject::from(env.new_string(t)?), JObject::from(env.new_string(lang)?));
        env.call_method(a, "speak", "(Ljava/lang/String;Ljava/lang/String;FFF)V", &[JValue::Object(&t), JValue::Object(&lang), JValue::Float(pitch), JValue::Float(rate), JValue::Float(vol)])?;
        Ok(())
    });
}
pub fn copy_text(t: &str) {
    with(|env, a| {
        let t = JObject::from(env.new_string(t)?);
        env.call_method(a, "copyText", "(Ljava/lang/String;)V", &[JValue::Object(&t)])?;
        Ok(())
    });
}
/// A web page, in the phone's browser.
pub fn open_url(u: &str) {
    with(|env, a| {
        let u = JObject::from(env.new_string(u)?);
        env.call_method(a, "openUrl", "(Ljava/lang/String;)V", &[JValue::Object(&u)])?;
        Ok(())
    });
}
/// The phone's share sheet, with this text in it.
pub fn share(t: &str) {
    with(|env, a| {
        let t = JObject::from(env.new_string(t)?);
        env.call_method(a, "shareText", "(Ljava/lang/String;)V", &[JValue::Object(&t)])?;
        Ok(())
    });
}
pub fn vibrate(ms: u32) {
    with(|env, a| {
        env.call_method(a, "vibrate", "(I)V", &[JValue::Int(ms as i32)])?;
        Ok(())
    });
}
/// Draw at the screen's highest refresh rate, or at 60 Hz (cooler, and plenty for this game).
pub fn max_fps(on: bool) {
    with(|env, a| {
        env.call_method(a, "maxFps", "(Z)V", &[JValue::Bool(on as u8)])?;
        Ok(())
    });
}
/// The display cutout: top, right, bottom, left, in egui points.
pub fn insets() -> [f32; 4] {
    with(|env, a| {
        let o = env.call_method(a, "insets", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()
    .map_or([0.0; 4], |s| {
        let v: Vec<f32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() == 4 {
            [v[0].clamp(0.0, 80.0), v[1].clamp(0.0, 80.0), v[2].clamp(0.0, 60.0), v[3].clamp(0.0, 80.0)]
        } else {
            [0.0; 4]
        }
    })
}
/// The game has drawn its first frames: `MainActivity`'s splash goes.
pub fn splash_done() {
    with(|env, a| {
        env.call_method(a, "splashDone", "()V", &[])?;
        Ok(())
    });
}
/// Back on the main menu: go to the launcher, as back does in every app.
pub fn leave() {
    with(|env, a| {
        env.call_method(a, "leave", "()V", &[])?;
        Ok(())
    });
}

/// Start typing into this field with the phone's keyboard (the game draws the field: `ui::text_field`).
pub fn text_start(field: &str, current: &str) {
    with(|env, a| {
        let (f, c) = (JObject::from(env.new_string(field)?), JObject::from(env.new_string(current)?));
        env.call_method(a, "startText", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&f), JValue::Object(&c)])?;
        Ok(())
    });
}
/// Done with the field: the keyboard goes away.
pub fn text_end() {
    with(|env, a| {
        env.call_method(a, "endText", "()V", &[])?;
        Ok(())
    });
}
/// The field being typed in: (field, text, caret in chars, end: 0 typing, 1 finished, 2 finished with enter,
/// 3 a chat message sent with the keyboard, still typing). A finished field is reported once.
pub fn text_state() -> Option<(String, String, usize, u8)> {
    let s = with(|env, a| {
        let o = env.call_method(a, "textState", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()?;
    let mut it = s.splitn(4, '\u{1f}');
    let field = it.next()?.to_string();
    // the caret comes in UTF-16 units: as chars it's close enough for drawing it
    let sel = it.next()?.parse().unwrap_or(usize::MAX);
    let end = it.next()?.parse().unwrap_or(1);
    Some((field, it.next().unwrap_or("").to_string(), sel, end))
}
/// Empty the field being typed in, keeping the keyboard (a message was sent).
pub fn text_clear() {
    with(|env, a| {
        env.call_method(a, "textClear", "()V", &[])?;
        Ok(())
    });
}
/// The keyboard's height in pixels, None where Android doesn't tell (before Android 11).
pub fn ime_height() -> Option<f32> {
    let h = with(|env, a| Ok(env.call_method(a, "imeHeight", "()I", &[])?.i()?)).unwrap_or(0);
    (h >= 0).then_some(h as f32)
}
/// A key the keyboard sent as a key press, which ended up in the game's input queue: back to the field.
pub fn text_key(code: i32) {
    with(|env, a| {
        env.call_method(a, "textKey", "(I)V", &[JValue::Int(code)])?;
        Ok(())
    });
}
pub fn text_insert(t: &str) {
    with(|env, a| {
        let t = JObject::from(env.new_string(t)?);
        env.call_method(a, "textInsert", "(Ljava/lang/String;)V", &[JValue::Object(&t)])?;
        Ok(())
    });
}

/// Vulkan if this phone has a working driver for it, GLES otherwise. A driver can take its time
/// waking up, or never come back at all; everything hangs on this thread, and Android calls an app
/// "not responding" after 5 seconds, so it gets a thread of its own and a limit.
pub fn backends() -> egui_wgpu::wgpu::Backends {
    use egui_wgpu::wgpu;
    const PROBE_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);
    let t0 = std::time::Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("vulkan-probe".into()).spawn(move || {
        let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
        d.backends = wgpu::Backends::VULKAN;
        let n = pollster::block_on(wgpu::Instance::new(d).enumerate_adapters(wgpu::Backends::VULKAN)).len();
        let _ = tx.send(n);
    });
    let n = if spawned.is_ok() { rx.recv_timeout(PROBE_LIMIT).ok() } else { None };
    match n {
        Some(n) => log::info!("{n} Vulkan adapter(s), found in {} ms", t0.elapsed().as_millis()),
        None => log::warn!("the Vulkan driver didn't answer within {PROBE_LIMIT:?}; using GLES"),
    }
    if n.unwrap_or(0) > 0 {
        wgpu::Backends::VULKAN
    } else {
        wgpu::Backends::GL
    }
}

// ---------- notifications ----------
/// Who to check notifications for in the background, while the game is closed (`NotesJob` in Java):
/// the server's HTTP address, friend code and secret. Empty, or `on` false: nobody, no checks.
pub fn notes_account(http: &str, code: &str, secret: &str, on: bool) {
    with(|env, a| {
        let (h, c, s) = (JObject::from(env.new_string(http)?), JObject::from(env.new_string(code)?), JObject::from(env.new_string(secret)?));
        env.call_method(a, "notesAccount", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V", &[JValue::Object(&h), JValue::Object(&c), JValue::Object(&s), JValue::Bool(on as u8)])?;
        Ok(())
    });
}
/// Ask for notifications (Android 13 and up ask the player). By itself (`tapped` false) only the
/// first time; the player switching them on asks again, or opens the phone's settings when asking can't.
pub fn ask_notify(tapped: bool) {
    with(|env, a| {
        env.call_method(a, "askNotify", "(Z)V", &[JValue::Bool(tapped as u8)])?;
        Ok(())
    });
}
/// Whether notifications can be shown: "granted", "ask" (the player can be asked), "blocked" (only the
/// phone's settings can turn them on).
pub fn notify_state() -> String {
    with(|env, a| {
        let o = env.call_method(a, "notifyState", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()
    .unwrap_or_default()
}
/// A notification from the server. Shown only while the game isn't on screen, and each one once
/// (the background check knows which it has had).
pub fn notify(n: &crate::net::Note) {
    with(|env, a| {
        let (from, name, text, room) = (JObject::from(env.new_string(&n.from)?), JObject::from(env.new_string(&n.name)?), JObject::from(env.new_string(&n.text)?), JObject::from(env.new_string(&n.room)?));
        env.call_method(a, "note", "(JILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Long(n.id as i64), JValue::Int(n.kind as i32), JValue::Object(&from), JValue::Object(&name), JValue::Object(&text), JValue::Object(&room)])?;
        Ok(())
    });
}
/// A `Note` message as it arrives on the friends socket's own thread.
pub fn note_json(t: &str) {
    if let Ok(crate::net::FromServer::Note { note }) = serde_json::from_str(t) {
        notify(&note);
    }
}
/// A `Latest` message as it arrives on a socket's own thread: a game in the background says when a
/// new build is out (`Notes.newBuild`), as soon as the server is.
pub fn latest_json(t: &str) {
    if let Ok(crate::net::FromServer::Latest { build }) = serde_json::from_str(t) {
        if build > crate::net::APP_BUILD {
            with(|env, a| {
                env.call_method(a, "latest", "(I)V", &[JValue::Int(build as i32)])?;
                Ok(())
            });
        }
    }
}
/// Pick an image for the profile picture (the phone's picker); `take_pic` has it once it's ready.
pub fn pick_pic() {
    with(|env, a| {
        env.call_method(a, "pickPic", "()V", &[])?;
        Ok(())
    });
}
/// The picked profile picture, once: a square PNG of `PIC_PX` pixels, base64.
pub fn take_pic() -> Option<String> {
    with(|env, a| {
        let o = env.call_method(a, "takePic", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()
    .filter(|s| !s.is_empty())
}
/// What a tapped notification asks for, once: "room:CODE" (an invite) or "chat:CODE" (a message).
pub fn take_open() -> Option<String> {
    with(|env, a| {
        let o = env.call_method(a, "takeOpen", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()
    .filter(|s| !s.is_empty())
}

// ---------- updating ----------
/// The server names `build` as the newest: find out whether the APK at `url` is (see `update_state`).
pub fn update_check(url: &str, build: u32) {
    with(|env, a| {
        let u = JObject::from(env.new_string(url)?);
        env.call_method(a, "updateCheck", "(Ljava/lang/String;I)V", &[JValue::Object(&u), JValue::Int(build as i32)])?;
        Ok(())
    });
}
/// Download build `build` (checked: never one that's no newer) and hand it to the system's installer,
/// which asks the player; while that waits, this brings it back.
pub fn update(url: &str, build: u32) {
    with(|env, a| {
        let u = JObject::from(env.new_string(url)?);
        env.call_method(a, "update", "(Ljava/lang/String;I)V", &[JValue::Object(&u), JValue::Int(build as i32)])?;
        Ok(())
    });
}
/// How the update is going: "" (not started), "check" (looking whether the published APK is new),
/// "stale" (it isn't yet), "get:<percent>", "install" (the installer waits), "done", "err:<why>".
pub fn update_state() -> String {
    with(|env, a| {
        let o = env.call_method(a, "updateState", "()Ljava/lang/String;", &[])?.l()?;
        text(env, o)
    })
    .flatten()
    .unwrap_or_default()
}

// ---------- AR (`ar`): the back camera and the phone's rotation, `MainActivity`'s `ArCam` ----------
/// Open the camera (asking for the permission first, if it has to).
pub fn ar_start() {
    with(|env, a| {
        env.call_method(a, "arStart", "()V", &[])?;
        Ok(())
    });
}
pub fn ar_stop() {
    with(|env, a| {
        env.call_method(a, "arStop", "()V", &[])?;
        Ok(())
    });
}
/// "off", "asking", "denied", "nocam", "starting", "on" or "error". (Asked every frame: in a local frame of
/// its own, so its references don't pile up on this thread.)
pub fn ar_state() -> String {
    with(|env, a| {
        env.with_local_frame(4, |env| {
            let o = env.call_method(a, "arState", "()Ljava/lang/String;", &[])?.l()?;
            text(env, o)
        })
    })
    .flatten()
    .unwrap_or_default()
}
/// The newest camera frame since the last call (header and I420, `ar::parse_frame`).
pub fn ar_frame() -> Option<Vec<u8>> {
    with(|env, a| {
        env.with_local_frame(4, |env| {
            let o = env.call_method(a, "arFrame", "()[B", &[])?.l()?;
            if o.is_null() {
                return Ok(None);
            }
            let arr = jni::objects::JByteArray::from(o);
            Ok(Some(env.convert_byte_array(&arr)?))
        })
    })
    .flatten()
}
/// Pin the match in ARCore's world (metres; turned `yaw` about up), so it stays put as ARCore learns the room.
pub fn ar_anchor(p: glam::Vec3, yaw: f32) {
    with(|env, a| {
        env.call_method(a, "arAnchor", "(FFFF)V", &[JValue::Float(p.x), JValue::Float(p.y), JValue::Float(p.z), JValue::Float(yaw)])?;
        Ok(())
    });
}
pub fn ar_unanchor() {
    with(|env, a| {
        env.call_method(a, "arUnanchor", "()V", &[])?;
        Ok(())
    });
}
