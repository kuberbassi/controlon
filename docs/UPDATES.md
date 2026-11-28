# Updates

The Windows companion is configured for signed Tauri updates from
`kuberbassi/controlon`. The Rust core ships inside the companion, so updating
the companion will update the core with it.

The updater shell is present, but the release workflow and in-app update screen
are not finished. No update has been published. Keep the Tauri private key and
Android release keystore backed up; changing either key breaks updates for
existing installs.

Do not publish a release until the owner has installed both apps and completed
the [local test plan](LOCAL_TESTING.md).
