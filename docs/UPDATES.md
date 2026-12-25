# Updates

Both the Windows companion and Android app check GitHub Releases on `kuberbassi/controlon` directly.

- **Windows:** Checks 10 seconds after launch and every 6 hours. When **Automatic updates** is enabled (default ON), it selects `*-windows-x64-setup.exe`, restricts download URLs to this repository, verifies the SHA-256 digest, shuts down the ViGEm bridge, and runs the per-user NSIS installer silently (`/S /UPDATE /R`) with no UAC prompt. Clicking **Check now** installs immediately when automatic updates are enabled. Downloaded installers are deleted from `updates/` on the next successful start.
- **Android:** Checks on app start and every 6 hours via WorkManager (plus boot rescheduling). It selects `*-android-universal.apk`, restricts download URLs to this repository, verifies the SHA-256 digest (falling back to `checksums-sha256.txt` if needed), and installs via `PackageInstaller` with `USER_ACTION_NOT_REQUIRED` on Android 12+ (or the system install prompt on older Android / before installer-of-record is established). Keep the release keystore backed up; changing it breaks updates for existing installs.

See [RELEASING.md](RELEASING.md) for the release pipeline. Do not ship a breaking release until you have completed the [local test plan](LOCAL_TESTING.md).
