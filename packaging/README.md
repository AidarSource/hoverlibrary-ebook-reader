# Windows releases

Use PowerShell 7 on Windows x64 with Rust stable (MSVC), rustfmt, Clippy, Visual Studio C++ build tools and the Windows SDK.

Run `./packaging/build.ps1` from the repository root. On first use the script downloads [Inno Setup](https://jrsoftware.org/inno-setup/downloads), checks the pinned SHA-256 and installs the compiler under `target/inno`. Use a clean workspace for release builds.

The script runs Rust checks, builds both packages and tests them using temporary destinations and redirected shortcuts. The test installer disables uninstall registration. The test does not launch the reader or check the Windows Search index.

- `dist/HoverLibrary-Setup.exe` installs for the current user. Choose a writable location. Setup keeps HoverLibrary as the final folder. Upgrade in the same location. To move the installation, uninstall before reinstalling.
- `dist/HoverLibrary-Portable.zip` contains the same app. Extract it and run `Start Menu Shortcut.cmd` with option A for Windows Search. Repeat after moving it. Use R before deleting it. Both editions share settings and the dictionary cache in AppData.

Run **Windows release** manually on a branch for a build without publication. To publish, push a new tag matching the version in Cargo.toml, such as `v1.0.0`. The workflow creates a GitHub Release with both unsigned files after tests pass. Leave release creation to the workflow.
