# HoverLibrary releases

Keep all platforms on `master`. [Desktop builds](../.github/workflows/release.yml) runs Windows, macOS and Linux jobs on every push to `master`, pull request targeting `master`, manual run and `v*` tag push. Only a tag push matching the Cargo version can publish a release. Download the build artifacts and screenshots from the workflow run to test a change before publishing.

## macOS

Use a Mac with Xcode, rustup, stable Rust, rustfmt and Clippy. Run `bash packaging/macos.sh` from the repository root. The script targets macOS 11 or later. It runs release tests and opens a separate trial app with generated EPUB and FB2 books in a temporary directory. It checks first launch, a second launch, duplicate imports, the reader, reopening the library and database integrity. Screenshots go to `target/screenshots`.

The script uses `lipo` to combine the Intel and Apple silicon builds. It packages the icon and font licenses, verifies the bundle signature and checks extraction through the updater. The output is `dist/HoverLibrary-macOS.zip`. Use `bash packaging/macos.sh --test-only` to run the native checks without building the ZIP.

The macOS jobs run on Intel and Apple silicon. The Apple silicon job builds the `macos-universal` artifact.

Default builds use an ad hoc signature. For a local Developer ID build, set `MACOS_SIGN_IDENTITY` to an installed Developer ID Application identity and `MACOS_NOTARY_PROFILE` to an existing notarytool keychain profile. With both set, the script submits the signed app to Apple and staples the ticket. Keep these credentials outside the repository. See [Apple’s notarization guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

## Linux

Use x86-64 Linux with stable Rust, rustfmt and Clippy. For Debian 12 or Ubuntu 24.04, install the dependencies and run the build from the repository root.

```bash
sudo apt-get install -y build-essential pkg-config libssl-dev libgl1-mesa-dev libgl1-mesa-dri \
  libxkbcommon-dev libxkbcommon-x11-0 libx11-dev libxi-dev libxcursor1 libxrandr2 \
  libxinerama1 libwayland-dev xauth xvfb zip
bash packaging/linux.sh
```

The Linux job runs the same trial as macOS using Xvfb and software rendering. It packages the release executable and both font licenses in `dist/HoverLibrary-Linux-x86_64.zip`. The updater verifies the signed archive, stages the executable alongside the current one and keeps a temporary hard link for rollback if restarting fails. Use a writable directory on a filesystem supporting hard links.

## Windows

Use PowerShell 7 on Windows x64 with Rust stable (MSVC), rustfmt, Clippy, Visual Studio C++ build tools and the Windows SDK.

Run `./packaging/build.ps1` from the repository root. On first use the script downloads [Inno Setup](https://jrsoftware.org/inno-setup/downloads), checks the pinned SHA-256 and installs the compiler under `target/inno`. Use a clean workspace for release builds.

The script runs Rust checks, builds both packages and tests them using temporary destinations and redirected shortcuts. The test installer disables uninstall registration. The test does not launch the reader or check the Windows Search index.

- `dist/HoverLibrary-Windows-Setup.exe` always installs for all users with administrator approval, in `Program Files\HoverLibrary` by default. You can change the parent folder. Setup adds a Start Menu shortcut automatically. Upgrades reuse the previous location. If an earlier version was installed only for the current user, Setup removes that copy first and keeps its desktop shortcut. Books, settings and reading positions stay in place.
- `dist/HoverLibrary-Windows-Portable.zip` contains the same app. Extract it and run `Start Menu Shortcut.cmd` with option A for Windows Search. Repeat after moving it. Use R before deleting it. Both editions share settings and the dictionary cache in AppData.

## Signed releases

The app trusts the Ed25519 public key in `src/release-public.pem`. Keep its matching private key outside the repository and back it up securely. Changing the public key without a migration breaks updates for existing installations.

1. Open the repository's **Settings**, then **Secrets and variables**, **Actions**, **New repository secret**.
2. Name it `HOVERLIBRARY_SIGNING_KEY`. Paste the complete private PEM, including its BEGIN and END lines. Keep the key out of logs, commits and chat.
3. Run **Desktop builds** manually to check all three platforms. On a matching version tag, publication requires both Windows packages. It includes the macOS archive when both Mac jobs pass and the Linux archive when the Linux job passes. Each published package has a verified signature. Restrict tag publication and workflow editing to trusted maintainers.

### Publish from PowerShell 7

Set the new package version in `Cargo.toml` and run `cargo check` to refresh `Cargo.lock`. Add a section for the version to `CHANGELOG.md` with a few short lines about what changed. The workflow adds them to the release page below the download links. Commit the release changes on `master`. From the repository root, run these commands to build and check the packages, tag the commit and push it with the tag.

```powershell
./packaging/build.ps1
$version = (Get-Content Cargo.toml | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value
git tag -a "v$version" -m "HoverLibrary v$version" && git push --atomic origin master "refs/tags/v$version"
```

Check **Actions** for the **Desktop builds** run. Use a fresh tag for each release.

For local signing, use OpenSSL 3 and run `./packaging/sign.ps1 -KeyFile <private-key-path>` after building. Each detached `.sig` signs the exact package filename, the tag including `v`, and the lowercase SHA-256 hex digest, in that order. Each field ends in a single LF. The message is UTF-8 without a BOM. These are application-level signatures. Windows Authenticode requires a separate certificate.

Both Windows editions download `HoverLibrary-Windows-Portable.zip` and its signature. The app checks the signature against the requested version before extracting only `HoverLibrary/HoverLibrary.exe`. It replaces the running executable in place. Installer registration and shortcuts stay unchanged.

The Mac updater downloads `HoverLibrary-macOS.zip` and its detached signature. It verifies the signature, stages the expected bundle files beside the installed app, checks the code signature, bundle identifier and version, then swaps the bundles and restarts. This requires a writable parent directory and a filesystem that supports atomic swaps. The GitHub workflow uses ad hoc Apple code signing and the project’s Ed25519 release signature. Apple notarization requires the separate credentials described above.
