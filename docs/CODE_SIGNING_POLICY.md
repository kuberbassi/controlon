# Code signing policy

Windows Authenticode code signing via SignPath Foundation is **planned / pending approval**. Until approved, Windows installers are unsigned and verified via SHA-256 checksums (`checksums-sha256.txt`), optional Ed25519 detached signatures (`checksums-sha256.txt.sig`), and GitHub Artifact Attestations.

Once approved:
Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## Team roles
- **Committers and reviewers:** [@kuberbassi](https://github.com/kuberbassi) (repository owner; MFA enabled on GitHub and SignPath)
- **Approvers:** [@kuberbassi](https://github.com/kuberbassi) (every signing request requires manual approval)

## Signed vs. upstream binaries
Only first-party ControlON binaries compiled from this repository by GitHub Actions are intended for signing. Third-party/upstream components (such as the ViGEmBus driver, if installed separately or referenced) are not signed with this project's certificate.

## Privacy policy
This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Network activity is limited to:
- Checking `https://api.github.com/repos/kuberbassi/controlon/releases/latest` (and downloading official updates from GitHub Releases) when auto-update or manual update check is enabled.
- Local LAN communication between the user's phone app and PC host.

## Uninstallation
Windows per-user installs can be removed cleanly via **Windows Settings → Apps → Installed apps → ControlON → Uninstall**. Android builds can be uninstalled via standard Android app settings.

For security reporting, see [SECURITY.md](../SECURITY.md).
