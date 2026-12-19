//! Android platform glue: JNI entry points and the action executor.
//!
//! Threading model: every entry point (`init`, `onMessage`, `backRequested`,
//! `lifecycle`) is invoked by Java on the main thread. The state mutex is never
//! held while calling back into Java, so re-entrancy cannot deadlock.

use crate::app::{self, Act};
use crate::ffi::*;
use crate::model::{State, Tab};
use std::ffi::CStr;
use std::os::raw::{c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const JNI_VERSION_1_6: jint = 0x0001_0006;

/// JavaVM* stored as usize (set once during `init`).
static JVM: AtomicUsize = AtomicUsize::new(0);
/// Global ref to MainActivity, stored as usize.
static ACTIVITY: AtomicUsize = AtomicUsize::new(0);
/// jmethodID of `MainActivity.call(String, String) -> String`.
static MID_CALL: AtomicUsize = AtomicUsize::new(0);

struct App {
    state: State,
}

static APP: Mutex<Option<App>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn jstr_to_string(bytes: &[u8]) -> String {
    // Decode Modified UTF-8 (Java): NUL is 0xC0 0x80, supplementary chars are
    // CESU-8 surrogate pairs.
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0 {
            out.push('\0');
            i += 1;
        } else if b < 0x80 {
            out.push(b as char);
            i += 1;
        } else if b == 0xC0 && i + 1 < bytes.len() && bytes[i + 1] == 0x80 {
            out.push('\0');
            i += 2;
        } else if b < 0xE0 {
            if i + 1 >= bytes.len() {
                break;
            }
            let c = (((b as u32 & 0x1F) << 6) | (bytes[i + 1] as u32 & 0x3F)) as u32;
            out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
            i += 2;
        } else if b < 0xF0 {
            if i + 2 >= bytes.len() {
                break;
            }
            let c = (((b as u32 & 0x0F) << 12)
                | ((bytes[i + 1] as u32 & 0x3F) << 6)
                | (bytes[i + 2] as u32 & 0x3F)) as u32;
            if (0xD800..0xDC00).contains(&c)
                && i + 5 < bytes.len()
                && bytes[i + 3] == 0xED
            {
                let c2 = (((bytes[i + 3] as u32 & 0x0F) << 12)
                    | ((bytes[i + 4] as u32 & 0x3F) << 6)
                    | (bytes[i + 5] as u32 & 0x3F)) as u32;
                if (0xDC00..0xE000).contains(&c2) {
                    let combined = 0x10000 + ((c - 0xD800) << 10) + (c2 - 0xDC00);
                    out.push(char::from_u32(combined).unwrap_or('\u{FFFD}'));
                    i += 6;
                    continue;
                }
            }
            out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
            i += 3;
        } else {
            // standard 4-byte UTF-8 (lenient)
            if i + 3 >= bytes.len() {
                break;
            }
            let c = (((b as u32 & 0x07) << 18)
                | ((bytes[i + 1] as u32 & 0x3F) << 12)
                | ((bytes[i + 2] as u32 & 0x3F) << 6)
                | (bytes[i + 3] as u32 & 0x3F)) as u32;
            out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
            i += 4;
        }
    }
    out
}

fn string_to_jbytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 2);
    for ch in s.chars() {
        let c = ch as u32;
        if c == 0 {
            out.push(0xC0);
            out.push(0x80);
        } else if c < 0x80 {
            out.push(c as u8);
        } else if c < 0x800 {
            out.push(0xC0 | (c >> 6) as u8);
            out.push(0x80 | (c & 0x3F) as u8);
        } else if c < 0x10000 {
            out.push(0xE0 | (c >> 12) as u8);
            out.push(0x80 | ((c >> 6) & 0x3F) as u8);
            out.push(0x80 | (c & 0x3F) as u8);
        } else {
            let v = c - 0x10000;
            let hi = 0xD800 + (v >> 10);
            let lo = 0xDC00 + (v & 0x3FF);
            for sur in [hi, lo] {
                out.push(0xE0 | (sur >> 12) as u8);
                out.push(0x80 | ((sur >> 6) & 0x3F) as u8);
                out.push(0x80 | (sur & 0x3F) as u8);
            }
        }
    }
    out
}

/// Get a JNIEnv for the calling thread, attaching it if necessary.
fn env_for_thread() -> *mut JNIEnv {
    let vm_addr = JVM.load(Ordering::SeqCst);
    if vm_addr == 0 {
        return ptr::null_mut();
    }
    unsafe {
        let vm = vm_addr as *mut JavaVM;
        let mut env: *mut c_void = ptr::null_mut();
        let r = ((**vm).GetEnv)(vm, &mut env, JNI_VERSION_1_6);
        if r != 0 || env.is_null() {
            let r2 = ((**vm).AttachCurrentThread)(vm, &mut env, ptr::null_mut());
            if r2 != 0 || env.is_null() {
                return ptr::null_mut();
            }
        }
        env as *mut JNIEnv
    }
}

fn clear_exception(env: *mut JNIEnv) {
    unsafe {
        if ((**env).ExceptionCheck)(env) {
            ((**env).ExceptionDescribe)(env);
            ((**env).ExceptionClear)(env);
        }
    }
}

/// Call `MainActivity.call(method, arg)` and return its result ("" on failure).
fn call(method: &str, arg: &str) -> String {
    let env = env_for_thread();
    let activity = ACTIVITY.load(Ordering::SeqCst);
    let mid = MID_CALL.load(Ordering::SeqCst);
    if env.is_null() || activity == 0 || mid == 0 {
        return String::new();
    }
    unsafe {
        let env = env;
        let mut jmethod = string_to_jbytes(method);
        jmethod.push(0);
        let mut jarg = string_to_jbytes(arg);
        jarg.push(0);
        let s1 = ((**env).NewStringUTF)(env, jmethod.as_ptr() as *const c_char);
        let s2 = ((**env).NewStringUTF)(env, jarg.as_ptr() as *const c_char);
        if s1.is_null() || s2.is_null() {
            if !s1.is_null() {
                ((**env).DeleteLocalRef)(env, s1);
            }
            if !s2.is_null() {
                ((**env).DeleteLocalRef)(env, s2);
            }
            clear_exception(env);
            return String::new();
        }
        let mut args = [jvalue { l: s1 }, jvalue { l: s2 }];
        let res = ((**env).CallObjectMethodA)(
            env,
            activity as jobject,
            mid as jmethodID,
            args.as_mut_ptr(),
        );
        ((**env).DeleteLocalRef)(env, s1);
        ((**env).DeleteLocalRef)(env, s2);
        if ((**env).ExceptionCheck)(env) {
            clear_exception(env);
            if !res.is_null() {
                ((**env).DeleteLocalRef)(env, res);
            }
            return String::new();
        }
        if res.is_null() {
            return String::new();
        }
        let chars = ((**env).GetStringUTFChars)(env, res as jstring, ptr::null_mut());
        let out = if chars.is_null() {
            String::new()
        } else {
            let bytes = CStr::from_ptr(chars).to_bytes();
            let s = jstr_to_string(bytes);
            ((**env).ReleaseStringUTFChars)(env, res as jstring, chars);
            s
        };
        ((**env).DeleteLocalRef)(env, res);
        out
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let mut guard = match APP.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    guard.as_mut().map(|app| f(&mut app.state))
}

/// Run platform actions. Must be called WITHOUT holding the state lock.
fn execute(actions: Vec<Act>) {
    for a in actions {
        match a {
            Act::CreateTab(id, url) => {
                call("newTab", &format!("{}|{}", id, url));
            }
            Act::NewTab(url, incognito) => {
                let r = call("newTab", &format!("0|{}", url));
                if let Ok(id) = r.trim().parse::<u32>() {
                    with_state(|s| {
                        s.tabs.push(Tab::new(id, &url, incognito));
                        s.active = id;
                        s.save_tabs();
                    });
                    call("select", &id.to_string());
                }
            }
            Act::Open(id, url) => {
                call("open", &format!("{}|{}", id, url));
            }
            Act::Back(id) => { call("back", &id.to_string()); }
            Act::Forward(id) => { call("forward", &id.to_string()); }
            Act::Reload(id) => { call("reload", &id.to_string()); }
            Act::Stop(id) => { call("stop", &id.to_string()); }
            Act::Select(id) => { call("select", &id.to_string()); }
            Act::Close(id) => { call("close", &id.to_string()); }
            Act::Chrome(mode) => { call("chrome", &mode.to_string()); }
            Act::EvalChrome(js) => { call("eval", &format!("0|{}", js)); }
            Act::EvalContent(js) => { call("eval", &format!("1|{}", js)); }
            Act::Intent(url) => { call("intent", &url); }
            Act::Toast(msg) => { call("toast", &msg); }
            Act::Ua(desktop) => { call("ua", if desktop { "desktop" } else { "mobile" }); }
            Act::Cookies(accept) => { call("incognito", if accept { "0" } else { "1" }); }
            Act::ClearData => { call("clearData", ""); }
            Act::Finish => { call("finish", ""); }
            Act::StatusBar(color) => { call("statusbar", &color); }
            Act::PushThumbs => {
                let ids: Vec<u32> = with_state(|s| s.tabs.iter().map(|t| t.id).collect())
                    .unwrap_or_default();
                for id in ids {
                    let b64 = call("capture", &id.to_string());
                    if !b64.is_empty() {
                        call("eval", &format!("0|AURORA.thumb({},'{}')", id, b64));
                    }
                }
                call("eval", "0|AURORA.endThumbs()");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// JNI entry points (called by Rust.java on the main thread)
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn Java_com_aurora_browser_Rust_init(
    env: *mut JNIEnv,
    _clazz: jclass,
    activity: jobject,
    data_dir: jstring,
) {
    unsafe {
        // JavaVM
        let mut vm: *mut JavaVM = ptr::null_mut();
        if ((**env).GetJavaVM)(env, &mut vm) == 0 && !vm.is_null() {
            JVM.store(vm as usize, Ordering::SeqCst);
        }
        // global ref to the activity
        let global = ((**env).NewGlobalRef)(env, activity);
        if !global.is_null() {
            ACTIVITY.store(global as usize, Ordering::SeqCst);
        }
        // method id
        let cls = ((**env).FindClass)(env, b"com/aurora/browser/MainActivity\0".as_ptr() as *const c_char);
        if !cls.is_null() {
            let mid = ((**env).GetMethodID)(
                env,
                cls,
                b"call\0".as_ptr() as *const c_char,
                b"(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;\0".as_ptr()
                    as *const c_char,
            );
            if !mid.is_null() {
                MID_CALL.store(mid as usize, Ordering::SeqCst);
            }
            ((**env).DeleteLocalRef)(env, cls);
        }
        clear_exception(env);

        // data dir
        let mut dir = std::path::PathBuf::from("/data/local/tmp");
        if !data_dir.is_null() {
            let chars = ((**env).GetStringUTFChars)(env, data_dir, ptr::null_mut());
            if !chars.is_null() {
                let bytes = CStr::from_ptr(chars).to_bytes();
                dir = std::path::PathBuf::from(jstr_to_string(bytes));
                ((**env).ReleaseStringUTFChars)(env, data_dir, chars);
            }
        }
        clear_exception(env);

        // boot the browser state
        let actions = {
            let mut state = State::new(dir);
            state.load();
            let acts = app::init_actions(&mut state);
            let mut guard = match APP.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            *guard = Some(App { state });
            acts
        };
        execute(actions);
    }
}

#[no_mangle]
pub extern "C" fn Java_com_aurora_browser_Rust_onMessage(
    _env: *mut JNIEnv,
    _clazz: jclass,
    msg: jstring,
) {
    if msg.is_null() {
        return;
    }
    let text = unsafe {
        let env = env_for_thread();
        if env.is_null() {
            return;
        }
        let chars = ((**env).GetStringUTFChars)(env, msg, ptr::null_mut());
        if chars.is_null() {
            clear_exception(env);
            return;
        }
        let bytes = CStr::from_ptr(chars).to_bytes();
        let s = jstr_to_string(bytes);
        ((**env).ReleaseStringUTFChars)(env, msg, chars);
        clear_exception(env);
        s
    };

    let actions = with_state(|state| app::handle(state, &text, app::now_secs())).unwrap_or_default();
    execute(actions);
}

#[no_mangle]
pub extern "C" fn Java_com_aurora_browser_Rust_backRequested(
    _env: *mut JNIEnv,
    _clazz: jclass,
) -> jint {
    let (actions, handled) = with_state(|state| app::back(state)).unwrap_or((Vec::new(), false));
    execute(actions);
    if handled {
        0
    } else {
        1
    }
}

#[no_mangle]
pub extern "C" fn Java_com_aurora_browser_Rust_lifecycle(
    _env: *mut JNIEnv,
    _clazz: jclass,
    ev: jstring,
) {
    if ev.is_null() {
        return;
    }
    let text = unsafe {
        let env = env_for_thread();
        if env.is_null() {
            return;
        }
        let chars = ((**env).GetStringUTFChars)(env, ev, ptr::null_mut());
        if chars.is_null() {
            return;
        }
        let s = jstr_to_string(CStr::from_ptr(chars).to_bytes());
        ((**env).ReleaseStringUTFChars)(env, ev, chars);
        s
    };
    if text == "destroy" || text == "pause" {
        with_state(|state| state.save_all());
    }
}
