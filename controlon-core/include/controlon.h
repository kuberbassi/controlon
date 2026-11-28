#ifndef CONTROLON_CORE_H
#define CONTROLON_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ControlOnSession ControlOnSession;

/* Returns 0 on success, 1 on error. Random output is limited to 1..1024 bytes. */
int32_t controlon_random_bytes(uint8_t *output, size_t output_len);

/* Derive the 32-byte stable phone key from a 32-byte pairing secret and
   16-byte phone ID. Protect the output with the platform credential store. */
int32_t controlon_device_secret_derive(
    const uint8_t *pairing_secret,
    const uint8_t *phone_id,
    uint8_t *output_device_secret);

/* role: 0 host, 1 phone. Fixed inputs are 32, 32, 32, and 16 bytes. */
ControlOnSession *controlon_session_new(
    const uint8_t *master_secret,
    const uint8_t *host_nonce,
    const uint8_t *phone_nonce,
    const uint8_t *phone_id,
    uint32_t role);

/* Returns 0 on success, 1 on invalid/authentication error,
   2 when output capacity is too small, and 3 on contained panic. */
int32_t controlon_session_seal(
    ControlOnSession *session,
    const uint8_t *plaintext,
    size_t plaintext_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

int32_t controlon_session_open(
    ControlOnSession *session,
    const uint8_t *packet,
    size_t packet_len,
    uint8_t *output,
    size_t output_capacity,
    size_t *output_len);

void controlon_session_free(ControlOnSession *session);

#ifdef __cplusplus
}
#endif

#endif
