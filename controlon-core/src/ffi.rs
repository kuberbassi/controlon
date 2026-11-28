//! Small C ABI for the Windows adapter and platform clients that embed the
//! shared Rust session cipher.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    ptr, slice,
};

use ring::rand::{SecureRandom, SystemRandom};

use crate::secure_session::{
    derive_device_secret, SessionCipher, SessionRole, MAX_PLAINTEXT_BYTES,
};

const OK: i32 = 0;
const ERROR: i32 = 1;
const BUFFER_TOO_SMALL: i32 = 2;
const PANIC: i32 = 3;
const MAX_RANDOM_BYTES: usize = 1024;

pub struct ControlOnSession(SessionCipher);

/// Fill `output` with operating-system-backed cryptographic random bytes.
/// Lengths over 1024 bytes are rejected to keep foreign callers bounded.
#[no_mangle]
pub unsafe extern "C" fn controlon_random_bytes(output: *mut u8, output_len: usize) -> i32 {
    if output.is_null() || output_len == 0 || output_len > MAX_RANDOM_BYTES {
        return ERROR;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let bytes = unsafe { slice::from_raw_parts_mut(output, output_len) };
        SystemRandom::new().fill(bytes).map_err(|_| ERROR)
    }));
    match result {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => PANIC,
    }
}

/// Derive a stable per-phone 32-byte device secret from the one-time pairing
/// secret. The caller remains responsible for secure storage of the output.
#[no_mangle]
pub unsafe extern "C" fn controlon_device_secret_derive(
    pairing_secret: *const u8,
    phone_id: *const u8,
    output: *mut u8,
) -> i32 {
    if pairing_secret.is_null() || phone_id.is_null() || output.is_null() {
        return ERROR;
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        let pairing_secret = unsafe { copy_fixed::<32>(pairing_secret) }.ok_or(ERROR)?;
        let phone_id = unsafe { copy_fixed::<16>(phone_id) }.ok_or(ERROR)?;
        let device_secret = derive_device_secret(&pairing_secret, &phone_id).map_err(|_| ERROR)?;
        unsafe { ptr::copy_nonoverlapping(device_secret.as_ptr(), output, device_secret.len()) };
        Ok::<(), i32>(())
    }));
    match result {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => PANIC,
    }
}

/// Create a connection cipher. `role` is 0 for host and 1 for phone.
/// All four fixed-size inputs must point to readable buffers of the documented
/// lengths. The returned handle is owned by the caller until `session_free`.
#[no_mangle]
pub unsafe extern "C" fn controlon_session_new(
    master_secret: *const u8,
    host_nonce: *const u8,
    phone_nonce: *const u8,
    phone_id: *const u8,
    role: u32,
) -> *mut ControlOnSession {
    if [master_secret, host_nonce, phone_nonce, phone_id]
        .iter()
        .any(|pointer| pointer.is_null())
    {
        return ptr::null_mut();
    }
    let role = match role {
        0 => SessionRole::Host,
        1 => SessionRole::Phone,
        _ => return ptr::null_mut(),
    };

    let created = catch_unwind(AssertUnwindSafe(|| {
        let secret = unsafe { copy_fixed::<32>(master_secret) }?;
        let host = unsafe { copy_fixed::<32>(host_nonce) }?;
        let phone = unsafe { copy_fixed::<32>(phone_nonce) }?;
        let id = unsafe { copy_fixed::<16>(phone_id) }?;
        SessionCipher::new(&secret, &host, &phone, &id, role).ok()
    }));
    match created {
        Ok(Some(session)) => Box::into_raw(Box::new(ControlOnSession(session))),
        _ => ptr::null_mut(),
    }
}

/// Encrypt one message into `output`. On BUFFER_TOO_SMALL, `output_len` is set
/// to the required length and the session sequence is left unchanged.
#[no_mangle]
pub unsafe extern "C" fn controlon_session_seal(
    session: *mut ControlOnSession,
    plaintext: *const u8,
    plaintext_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> i32 {
    if session.is_null() || output_len.is_null() || (plaintext_len > 0 && plaintext.is_null()) {
        return ERROR;
    }
    if plaintext_len > MAX_PLAINTEXT_BYTES {
        return ERROR;
    }
    let required = plaintext_len + 24;
    unsafe { *output_len = required };
    if output.is_null() || output_capacity < required {
        return BUFFER_TOO_SMALL;
    }

    let result = catch_unwind(AssertUnwindSafe(|| {
        let input = if plaintext_len == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(plaintext, plaintext_len) }
        };
        let sealed = unsafe { &mut *session }.0.seal(input).map_err(|_| ERROR)?;
        unsafe { ptr::copy_nonoverlapping(sealed.as_ptr(), output, sealed.len()) };
        Ok::<(), i32>(())
    }));
    match result {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => PANIC,
    }
}

/// Authenticate and decrypt one message. On BUFFER_TOO_SMALL, the expected
/// plaintext size is returned without consuming the receive sequence.
#[no_mangle]
pub unsafe extern "C" fn controlon_session_open(
    session: *mut ControlOnSession,
    packet: *const u8,
    packet_len: usize,
    output: *mut u8,
    output_capacity: usize,
    output_len: *mut usize,
) -> i32 {
    if session.is_null() || packet.is_null() || output_len.is_null() || packet_len < 24 {
        return ERROR;
    }
    let required = packet_len - 24;
    unsafe { *output_len = required };
    if (required > 0 && output.is_null()) || output_capacity < required {
        return BUFFER_TOO_SMALL;
    }

    let result = catch_unwind(AssertUnwindSafe(|| {
        let input = unsafe { slice::from_raw_parts(packet, packet_len) };
        let plaintext = unsafe { &mut *session }.0.open(input).map_err(|_| ERROR)?;
        if !plaintext.is_empty() {
            unsafe { ptr::copy_nonoverlapping(plaintext.as_ptr(), output, plaintext.len()) };
        }
        unsafe { *output_len = plaintext.len() };
        Ok::<(), i32>(())
    }));
    match result {
        Ok(Ok(())) => OK,
        Ok(Err(code)) => code,
        Err(_) => PANIC,
    }
}

/// Release a handle created by `controlon_session_new`.
#[no_mangle]
pub unsafe extern "C" fn controlon_session_free(session: *mut ControlOnSession) {
    if !session.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(Box::from_raw(session));
        }));
    }
}

unsafe fn copy_fixed<const N: usize>(pointer: *const u8) -> Option<[u8; N]> {
    if pointer.is_null() {
        return None;
    }
    let bytes = unsafe { slice::from_raw_parts(pointer, N) };
    let mut result = [0; N];
    result.copy_from_slice(bytes);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_pairing_derivation_matches_the_shared_rust_implementation() {
        let pairing_secret = [0x4D; 32];
        let phone_id = [0x71; 16];
        let mut output = [0u8; 32];
        assert_eq!(
            unsafe {
                controlon_device_secret_derive(
                    pairing_secret.as_ptr(),
                    phone_id.as_ptr(),
                    output.as_mut_ptr(),
                )
            },
            OK
        );
        assert_eq!(
            output,
            derive_device_secret(&pairing_secret, &phone_id).unwrap()
        );
    }

    #[test]
    fn exported_random_source_fills_bounded_buffers() {
        let mut output = [0u8; 32];
        assert_eq!(
            unsafe { controlon_random_bytes(output.as_mut_ptr(), output.len()) },
            OK
        );
        assert!(output.iter().any(|byte| *byte != 0));
        assert_eq!(
            unsafe { controlon_random_bytes(ptr::null_mut(), 32) },
            ERROR
        );
        assert_eq!(
            unsafe { controlon_random_bytes(output.as_mut_ptr(), 0) },
            ERROR
        );
        let mut oversized = vec![0u8; MAX_RANDOM_BYTES + 1];
        assert_eq!(
            unsafe { controlon_random_bytes(oversized.as_mut_ptr(), oversized.len()) },
            ERROR
        );
    }

    #[test]
    fn exported_session_functions_exchange_authenticated_frames() {
        let secret = [7u8; 32];
        let host_nonce = [8u8; 32];
        let phone_nonce = [9u8; 32];
        let phone_id = [10u8; 16];
        let host = unsafe {
            controlon_session_new(
                secret.as_ptr(),
                host_nonce.as_ptr(),
                phone_nonce.as_ptr(),
                phone_id.as_ptr(),
                0,
            )
        };
        let phone = unsafe {
            controlon_session_new(
                secret.as_ptr(),
                host_nonce.as_ptr(),
                phone_nonce.as_ptr(),
                phone_id.as_ptr(),
                1,
            )
        };
        assert!(!host.is_null() && !phone.is_null());

        let plaintext = b"input from phone 2";
        let mut packet = vec![0u8; plaintext.len() + 24];
        let mut packet_len = 0;
        assert_eq!(
            unsafe {
                controlon_session_seal(
                    phone,
                    plaintext.as_ptr(),
                    plaintext.len(),
                    packet.as_mut_ptr(),
                    packet.len(),
                    &mut packet_len,
                )
            },
            OK
        );

        let mut output = vec![0u8; plaintext.len()];
        let mut output_len = 0;
        assert_eq!(
            unsafe {
                controlon_session_open(
                    host,
                    packet.as_ptr(),
                    packet_len,
                    output.as_mut_ptr(),
                    output.len(),
                    &mut output_len,
                )
            },
            OK
        );
        assert_eq!(&output[..output_len], plaintext);

        unsafe {
            controlon_session_free(host);
            controlon_session_free(phone);
        }
    }
}
