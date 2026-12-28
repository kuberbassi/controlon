package com.kuberbassi.controlon

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.util.Base64

class AppUpdaterTest {
    @Test
    fun embeddedPublicKeyMatchesRepoKeyFileAndSpkiHeader() {
        val spki = AppUpdater.decodeSpkiPublicKey(AppUpdater.UPDATE_SIGNING_PUBLIC_KEY_B64)
        assertEquals(44, spki.size)
        assertTrue(spki.copyOfRange(0, 12).contentEquals(AppUpdater.ED25519_SPKI_PREFIX))

        val keyFile = listOf(
            File("../../keys/update-signing.pub"),
            File("../keys/update-signing.pub"),
            File("keys/update-signing.pub"),
        ).firstOrNull { it.exists() }
        if (keyFile != null) {
            assertEquals(keyFile.readText().trim(), AppUpdater.UPDATE_SIGNING_PUBLIC_KEY_B64.trim())
        }
    }

    @Test
    fun downloadUrlPolicyAllowsOfficialOriginsAndRejectsOthers() {
        assertTrue(
            AppUpdater.isAllowedDownloadUrl(
                "https://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/download/v2.0.12/ControlON-2.0.12-android-universal.apk",
            ),
        )
        assertTrue(
            AppUpdater.isAllowedDownloadUrl(
                "https://objects.githubusercontent.com/github-production-release-asset/123",
            ),
        )
        assertTrue(
            AppUpdater.isAllowedDownloadUrl(
                "https://release-assets.githubusercontent.com/github-production-release-asset/456",
            ),
        )
        assertFalse(AppUpdater.isAllowedDownloadUrl("https://evil.example.com/app.apk"))
        assertFalse(
            AppUpdater.isAllowedDownloadUrl(
                "http://github.com/${BuildConfig.GITHUB_REPOSITORY}/releases/download/v2.0.12/app.apk",
            ),
        )
    }

    @Test
    fun parseChecksumHandlesTextBinaryCaseAndRejectsInvalidHex() {
        val hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        val binary = "$hash *ControlON-2.0.12-android-universal.apk\n"
        assertEquals(hash, AppUpdater.parseChecksumForAsset(binary, "ControlON-2.0.12-android-universal.apk"))

        val textUpper = "${hash.uppercase()}  release-assets/ControlON-2.0.12-android-universal.apk\n"
        assertEquals(hash, AppUpdater.parseChecksumForAsset(textUpper, "controlon-2.0.12-android-universal.apk"))

        assertNull(AppUpdater.parseChecksumForAsset(binary, "Other.apk"))
        assertNull(AppUpdater.parseChecksumForAsset("${"g".repeat(64)}  ControlON-2.0.12-android-universal.apk", "ControlON-2.0.12-android-universal.apk"))
    }

    @Test
    fun resolveExpectedSha256VerifiesSignatureFirstAndFailsClosed() {
        val hash = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        val manifest = "$hash  ControlON-2.0.12-android-universal.apk\n".toByteArray(Charsets.UTF_8)
        val validSig = Base64.getEncoder().encodeToString(ByteArray(64) { 0x42 })
        var verifierCalled = false

        val resolved = AppUpdater.resolveExpectedSha256(
            manifestBytes = manifest,
            sigText = validSig,
            assetName = "ControlON-2.0.12-android-universal.apk",
            verifier = { msg, sig, spki ->
                verifierCalled = true
                msg.contentEquals(manifest) && sig.size == 64 && spki.size == 44
            },
        )
        assertTrue(verifierCalled)
        assertEquals(hash, resolved)

        try {
            AppUpdater.resolveExpectedSha256(
                manifestBytes = manifest,
                sigText = validSig,
                assetName = "ControlON-2.0.12-android-universal.apk",
                verifier = { _, _, _ -> false },
            )
            fail("Expected failure when Ed25519 signature verification returns false")
        } catch (expected: IllegalStateException) {
            assertTrue(expected.message!!.contains("Ed25519 signature verification failed"))
        }

        try {
            AppUpdater.resolveExpectedSha256(
                manifestBytes = manifest,
                sigText = "not-valid-base64!!!",
                assetName = "ControlON-2.0.12-android-universal.apk",
                verifier = { _, _, _ -> true },
            )
            fail("Expected failure on invalid base64 signature")
        } catch (expected: IllegalStateException) {
            assertTrue(expected.message!!.contains("invalid base64"))
        }

        try {
            AppUpdater.resolveExpectedSha256(
                manifestBytes = manifest,
                sigText = Base64.getEncoder().encodeToString(ByteArray(32) { 0x01 }),
                assetName = "ControlON-2.0.12-android-universal.apk",
                verifier = { _, _, _ -> true },
            )
            fail("Expected failure on wrong signature length")
        } catch (expected: IllegalStateException) {
            assertTrue(expected.message!!.contains("Ed25519 signature verification failed"))
        }

        try {
            AppUpdater.resolveExpectedSha256(
                manifestBytes = manifest,
                sigText = validSig,
                assetName = "Missing.apk",
                verifier = { _, _, _ -> true },
            )
            fail("Expected failure when asset is missing from signed manifest")
        } catch (expected: IllegalStateException) {
            assertTrue(expected.message!!.contains("does not contain a checksum"))
        }
    }
}
