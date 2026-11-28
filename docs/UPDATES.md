# Updates

The desktop companion and Rust controller core should update from
[kuberbassi/controlon](https://github.com/kuberbassi/controlon).

## Release flow

1. GitHub Actions builds the companion and matching Rust core.
2. A versioned GitHub Release publishes the app, core, and checksums.
3. The companion checks for a newer release when allowed by Settings.
4. It downloads and verifies the release, then stages it for restart.
5. The app and core update together so their versions stay compatible.

Updates must use published release artifacts with verified signatures and
checksums. The app must not run binaries downloaded from an unpinned branch or
replace the current install before verification. Failed startup should restore
the previous version.

Installed mode can update under the user's app-data folder. Portable mode must
stage updates beside the executable and explain when that folder cannot be
written. The user can turn automatic checks and installs off.

The repository exists, but has no release workflow or updater yet.

The release workflow must stay manual. Do not publish an installer or GitHub
Release until the owner has installed it locally and finished
[`LOCAL_TESTING.md`](LOCAL_TESTING.md).
