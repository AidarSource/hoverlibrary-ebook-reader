# Windows releases

Use PowerShell 7 on Windows x64 with Rust stable (MSVC), rustfmt, Clippy, Visual Studio C++ build tools and the Windows SDK.

Run `./packaging/build.ps1` from the repository root. On first use the script downloads [Inno Setup](https://jrsoftware.org/inno-setup/downloads), checks the pinned SHA-256 and installs the compiler under `target/inno`. Use a clean workspace for release builds.

The script runs Rust checks, builds both packages and tests them using temporary destinations and redirected shortcuts. The test installer disables uninstall registration. The test does not launch the reader or check the Windows Search index.

- `dist/HoverLibrary-Setup.exe` defaults to `Program Files\HoverLibrary` for all users with administrator approval. Choose the current user for a per-user installation without elevation. Both modes let you change the parent folder and add a Start Menu shortcut automatically. Upgrades reuse the previous mode and location by default. To switch modes, uninstall before reinstalling.
- `dist/HoverLibrary-Portable.zip` contains the same app. Extract it and run `Start Menu Shortcut.cmd` with option A for Windows Search. Repeat after moving it. Use R before deleting it. Both editions share settings and the dictionary cache in AppData.

## Signed releases

The app trusts the Ed25519 public key in `src/release-public.pem`. Keep its matching private key outside the repository and back it up securely. Changing the public key without a migration breaks updates for existing installations.

1. Open the repository's **Settings**, then **Secrets and variables**, **Actions**, **New repository secret**.
2. Name it `HOVERLIBRARY_SIGNING_KEY`. Paste the complete private PEM, including its BEGIN and END lines. Keep the key out of logs, commits and chat.
3. Run **Windows release** manually on a branch for an unsigned test build. To publish, push a version tag matching Cargo.toml. The tag workflow signs both packages and verifies each signature before creating the release. Only trusted maintainers should be able to publish tags or edit the workflow.

### Publish from PowerShell 7

Set the new package version in `Cargo.toml` and run `cargo check` to refresh `Cargo.lock`. Commit the release changes on `master`. From the repository root, run these commands to build and check the packages, tag the commit and push it with the tag.

```powershell
./packaging/build.ps1
$version = (Get-Content Cargo.toml | Select-String '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value
git tag -a "v$version" -m "HoverLibrary v$version" && git push --atomic origin master "refs/tags/v$version"
```

Check **Actions** for the **Windows release** run. Use a fresh tag for each release.

For local signing, use OpenSSL 3 and run `./packaging/sign.ps1 -KeyFile <private-key-path>` after building. Each detached `.sig` signs the exact package filename, the tag including `v`, and the lowercase SHA-256 hex digest, in that order. Each field ends in a single LF. The message is UTF-8 without a BOM. These are application-level signatures. Windows Authenticode requires a separate certificate.

Both editions download `HoverLibrary-Portable.zip` and its signature. The app checks the signature against the requested version before extracting only `HoverLibrary/HoverLibrary.exe`. It replaces the running executable in place. Installer registration and shortcuts stay unchanged.
