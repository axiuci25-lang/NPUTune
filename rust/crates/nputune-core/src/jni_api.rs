//! JNI 导出：供 Kotlin 前端同进程直接调用（com.nputune.bridge.NativeBridge）。
//! 所有数据以 JSON 字符串跨越 JNI 边界，接口极简且稳定。

use crate::engine;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

fn to_jstring(env: &mut JNIEnv, s: String) -> jstring {
    match env.new_string(s) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn jstr_to_string(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(|v| v.into()).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_com_nputune_bridge_NativeBridge_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
    exe_path: JString,
) -> jstring {
    let dir = jstr_to_string(&mut env, &data_dir);
    let exe = jstr_to_string(&mut env, &exe_path);
    let res = std::panic::catch_unwind(|| engine::init(&dir, &exe))
        .unwrap_or_else(|_| r#"{"error":"core panic during init"}"#.to_string());
    to_jstring(&mut env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_nputune_bridge_NativeBridge_nativeSnapshot(mut env: JNIEnv, _class: JClass) -> jstring {
    let res = std::panic::catch_unwind(|| engine::snapshot_json())
        .unwrap_or_else(|_| r#"{"error":"core panic during snapshot"}"#.to_string());
    to_jstring(&mut env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_nputune_bridge_NativeBridge_nativeCommand(
    mut env: JNIEnv,
    _class: JClass,
    cmd: JString,
) -> jstring {
    let cmd = jstr_to_string(&mut env, &cmd);
    let res = std::panic::catch_unwind(|| engine::command_json(&cmd))
        .unwrap_or_else(|_| r#"{"ok":false,"error":"core panic during command"}"#.to_string());
    to_jstring(&mut env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_nputune_bridge_NativeBridge_nativeShutdown(mut env: JNIEnv, _class: JClass) -> jstring {
    let res = std::panic::catch_unwind(engine::shutdown)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"core panic during shutdown"}"#.to_string());
    to_jstring(&mut env, res)
}

#[no_mangle]
pub extern "system" fn Java_com_nputune_bridge_NativeBridge_nativeVersion(mut env: JNIEnv, _class: JClass) -> jstring {
    to_jstring(&mut env, crate::APP_VERSION.to_string())
}
