# Updates

The Windows companion is configured for signed Tauri updates from
`kuberbassi/controlon`. The Rust core ships inside the companion, so updating
the companion will update the core with it.

The desktop companion checks GitHub Releases (`latest.json`) in the background and
from the tray menu or Settings panel, verifies Minisign signatures with the
embedded public key, and cleanly shuts down the ViGEm bridge before launching
the signed NSIS updater. Keep the Tauri private key and Android release keystore
backed up; changing either key breaks updates for existing installs.

Do not publish a release until the owner has installed both apps and completed
the [local test plan](LOCAL_TESTING.md).
