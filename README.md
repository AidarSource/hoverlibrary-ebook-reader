# HoverLibrary

HoverLibrary is an EPUB and FB2 ebook reader with a built-in English dictionary. Hover over a word to see definitions and examples without leaving the page.

## Screenshots

### Library

[![Library with book covers and a Continue Reading button](docs/screenshots/library.png)](docs/screenshots/library.png)

### Reading view

[![Reading view with a centered text column and progress indicator](docs/screenshots/reader.png)](docs/screenshots/reader.png)

### Hover dictionary

[![Definition and example for “unique” over the page](docs/screenshots/dictionary.png)](docs/screenshots/dictionary.png)

### Appearance

[![Appearance panel with themes, colors, text size and margins](docs/screenshots/appearance.png)](docs/screenshots/appearance.png)

## Platform support

| Platform | Status |
| --- | --- |
| Windows x64 | ✅ Supported |
| Linux x86-64 | Preview, tested on Debian 12 with X11 |
| macOS, Apple silicon and Intel | Preview, native verification pending |

## Features

- Read offline and resume where you left off.
- Use bundled and cached definitions offline. For other words, the app checks Cambridge Dictionary, then dictionaryapi.dev.
- Press `Alt+X` to turn hover lookup on or off.
- Adjust text size, margins, page color and text color.

## Install on Windows x64

Choose a download from **Releases** on GitHub.

- **Installer** - Run `HoverLibrary-Setup.exe` and choose a location. Setup adds a Start Menu shortcut.
- **Portable** - Extract `HoverLibrary-Portable.zip` and run `HoverLibrary.exe`. For Windows Search, run `Start Menu Shortcut.cmd` and type `A`.

On first launch, select an empty folder for your books or open an existing library.

## Install on macOS

Extract `HoverLibrary-macOS.zip` and move `HoverLibrary.app` to a writable location such as `~/Applications` before opening it. The default build uses an ad hoc signature. macOS may block downloaded builds without Apple notarization.

Select an empty folder or open a copy of your existing HoverLibrary folder. Keep `library.db` and all book folders together. The app stores its library selection, garden and dictionary cache in `~/Library/Application Support/HoverLibrary`.

The reader keeps the top-right window controls. Use Option+X for the hover dictionary. Control and Command both work for the appearance panel, zoom reset, wheel zoom, Select All and Copy.

## Install on Linux x86-64

Extract `HoverLibrary-Linux-x86_64.zip` to a writable directory and run `./HoverLibrary/HoverLibrary`. Use a desktop with OpenGL and an XDG desktop portal for file selection. HoverLibrary stores its settings and cache in `$XDG_DATA_HOME/HoverLibrary`, defaulting to `~/.local/share/HoverLibrary`.

## Updates

Starting with v1.0.3, the Library header shows your version. HoverLibrary checks GitHub for a stable release in the background each time it starts. Select **Check for updates** to check again at any time. The request includes no book or library data.

Select **Update and restart** to download and verify the signed package. Windows and Linux replace the running executable. Windows may request administrator approval for a protected folder. On macOS, the app verifies and swaps the whole bundle in its current folder. The reader restarts at the library.

For v1.0.2 and earlier, close HoverLibrary and upgrade manually once using the installer or the portable ZIP.

## Build from source

On Windows, install Rust stable (MSVC), Visual Studio C++ Build Tools and the Windows SDK. Run these commands from the project root.

```powershell
cargo build --release --locked
.\target\release\hoverlibrary.exe
```

On macOS, install Xcode, Python 3 and Rust stable through rustup. Run `bash packaging/macos.sh` from the project root to test the app and build the universal ZIP.

On x86-64 Linux, install the [build dependencies](packaging/README.md#linux) and run `bash packaging/linux.sh`.

The [Desktop builds workflow](.github/workflows/release.yml) checks Windows, macOS and Linux together on every push to `master` and every pull request targeting it. Publishing requires a matching version tag.

See [packaging and signing](packaging/README.md) for release instructions.

## License

HoverLibrary's source code is licensed under the [MIT License](LICENSE). This license excludes third-party fonts and dictionary content.
