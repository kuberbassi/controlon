use std::sync::Mutex;

use controlon_core::secure_session::{derive_device_secret, SessionCipher, SessionRole};
use jni::{
    objects::{JByteArray, JClass},
    sys::{jbyteArray, jlong},
    JNIEnv,
};

struct PhoneSession(Mutex<SessionCipher>);

#[no_mangle]
pub extern "system" fn Java_com_kuberbassi_controlon_NativeCore_nativeDeriveDeviceSecret(
    mut env: JNIEnv,
    _class: JClass,
    pairing_secret: JByteArray,
    phone_id: JByteArray,
) -> jbyteArray {
    let Ok(secret) = env.convert_byte_array(&pairing_secret) else {
        return std::ptr::null_mut();
    };
    let Ok(phone) = env.convert_byte_array(&phone_id) else {
        return std::ptr::null_mut();
    };
    let (Ok(secret), Ok(phone)) = (<[u8; 32]>::try_from(secret), <[u8; 16]>::try_from(phone))
    else {
        return std::ptr::null_mut();
    };
    let Ok(derived) = derive_device_secret(&secret, &phone) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&derived)
        .map_or(std::ptr::null_mut(), |array| array.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_kuberbassi_controlon_NativeCore_nativeCreateSession(
    mut env: JNIEnv,
    _class: JClass,
    secret: JByteArray,
    host_nonce: JByteArray,
    phone_nonce: JByteArray,
    phone_id: JByteArray,
) -> jlong {
    let (Ok(secret), Ok(host), Ok(phone), Ok(id)) = (
        env.convert_byte_array(&secret),
        env.convert_byte_array(&host_nonce),
        env.convert_byte_array(&phone_nonce),
        env.convert_byte_array(&phone_id),
    ) else {
        return 0;
    };
    let (Ok(secret), Ok(host), Ok(phone), Ok(id)) = (
        <[u8; 32]>::try_from(secret),
        <[u8; 32]>::try_from(host),
        <[u8; 32]>::try_from(phone),
        <[u8; 16]>::try_from(id),
    ) else {
        return 0;
    };
    let Ok(cipher) = SessionCipher::new(&secret, &host, &phone, &id, SessionRole::Phone) else {
        return 0;
    };
    Box::into_raw(Box::new(PhoneSession(Mutex::new(cipher)))) as jlong
}

#[no_mangle]
pub extern "system" fn Java_com_kuberbassi_controlon_NativeCore_nativeSeal(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    plaintext: JByteArray,
) -> jbyteArray {
    if handle == 0 {
        return std::ptr::null_mut();
    }
    let Ok(message) = env.convert_byte_array(&plaintext) else {
        return std::ptr::null_mut();
    };
    let session = unsafe { &*(handle as *const PhoneSession) };
    let Ok(mut cipher) = session.0.lock() else {
        return std::ptr::null_mut();
    };
    let Ok(packet) = cipher.seal(&message) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&packet)
        .map_or(std::ptr::null_mut(), |array| array.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_kuberbassi_controlon_NativeCore_nativeOpen(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    packet: JByteArray,
) -> jbyteArray {
    if handle == 0 {
        return std::ptr::null_mut();
    }
    let Ok(packet) = env.convert_byte_array(&packet) else {
        return std::ptr::null_mut();
    };
    let session = unsafe { &*(handle as *const PhoneSession) };
    let Ok(mut cipher) = session.0.lock() else {
        return std::ptr::null_mut();
    };
    let Ok(plaintext) = cipher.open(&packet) else {
        return std::ptr::null_mut();
    };
    env.byte_array_from_slice(&plaintext)
        .map_or(std::ptr::null_mut(), |array| array.into_raw())
}

#[no_mangle]
pub extern "system" fn Java_com_kuberbassi_controlon_NativeCore_nativeFreeSession(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            drop(Box::from_raw(handle as *mut PhoneSession));
        }
    }
}
