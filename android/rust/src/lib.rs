//! `app.antimony.Native.call(method, args)`: hands a method name and JSON arguments to
//! `antimony::mobile::call` and returns its JSON reply.

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;

#[no_mangle]
pub extern "system" fn Java_app_antimony_Native_call<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    method: JString<'local>,
    args: JString<'local>,
) -> jstring {
    let text = |env: &mut JNIEnv<'local>, s: &JString<'local>| -> String {
        env.get_string(s).map(Into::into).unwrap_or_default()
    };
    let method = text(&mut env, &method);
    let args = text(&mut env, &args);
    let reply = antimony::mobile::call(&method, &args);
    env.new_string(reply)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
