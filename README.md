# HoverLibrary

HoverLibrary is an EPUB and FB2 ebook reader for Windows with a built-in English dictionary. Hover over a word to see definitions and examples without leaving the page.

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
| Linux | Coming soon |
| macOS | Coming soon |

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

## Updates

Starting with v1.0.3, the Library header shows your version. HoverLibrary checks GitHub for a stable release in the background each time it starts. Select **Check for updates** to check again at any time. The request includes no book or library data.

Select **Update and restart** to download and verify the signed portable package. Both editions replace only the running executable in its current folder and reopen the library. Windows may request administrator approval for a protected folder. No installer is needed for these updates.

For v1.0.2 and earlier, close HoverLibrary and upgrade manually once using the installer or the portable ZIP.

## Build from source

Install Rust stable (MSVC), Visual Studio C++ Build Tools and the Windows SDK. Run these commands from the project root.

```powershell
cargo build --release --locked
.\target\release\hoverlibrary.exe
```

See [Windows releases](packaging/README.md) to build the installer and portable ZIP.

## License

HoverLibrary's source code is licensed under the [MIT License](LICENSE). This license excludes third-party fonts and dictionary content.
