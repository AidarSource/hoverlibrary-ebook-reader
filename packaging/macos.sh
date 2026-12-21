set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" = Darwin ]] || { echo "Run on macOS with Xcode installed." >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=11.0
export CARGO_TARGET_DIR="$PWD/target"
host=$(rustc -vV | awk '/^host: / {print $2}')
version=$(awk -F '"' '/^version = "/ {print $2; exit}' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
if [[ "${GITHUB_REF_TYPE:-}" = tag ]]; then
    [[ "$GITHUB_REF_NAME" = "v$version" ]]
fi

cargo test --release --locked --target "$host"
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
stage=$(mktemp -d "$PWD/target/mac.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
cp -R src fonts build.rs icon.ico Cargo.toml Cargo.lock "$stage/"
cargo build --release --locked --features isolated --target "$host" --manifest-path "$stage/Cargo.toml"
trial="$stage/Rust Trial.app"
mkdir -p "$trial/Contents/MacOS"
sed -e "s/@VERSION@/$version/g" -e 's/HoverLibrary/HoverLibraryTrial/g' packaging/Info.plist > "$trial/Contents/Info.plist"
cp "target/$host/release/hoverlibrary" "$trial/Contents/MacOS/HoverLibraryTrial"
codesign --force --sign - "$trial"
python3 packaging/smoke.py "$trial/Contents/MacOS/HoverLibraryTrial"
if [[ "${CI:-}" = true ]]; then
    sed -i '' 's/let linked = meta.is_symlink();/let linked = false;/' "$stage/src/library.rs"
    if cargo test --release --locked --features isolated --target "$host" --manifest-path "$stage/Cargo.toml" unix_rejects_links > "$stage/mutation.log" 2>&1; then
        echo "The linked-library regression went undetected." >&2
        exit 1
    fi
    grep -F "tests::unix_rejects_links_and_handles_long_unicode_names ... FAILED" "$stage/mutation.log"
fi
if [[ "${1:-}" = --test-only ]]; then
    exit 0
fi

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
app="$stage/HoverLibrary.app"
contents="$app/Contents"
icons="$stage/HoverLibrary.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$icons" dist
sed "s/@VERSION@/$version/g" packaging/Info.plist > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
cp fonts/Inter-OFL.txt fonts/OpenSans-OFL.txt "$contents/Resources/"
lipo -create target/{aarch64,x86_64}-apple-darwin/release/hoverlibrary -output "$contents/MacOS/HoverLibrary"
chmod 755 "$contents/MacOS/HoverLibrary"
lipo "$contents/MacOS/HoverLibrary" -verify_arch arm64 x86_64

python3 - "$icons" <<'PY'
from pathlib import Path
from struct import unpack_from
import subprocess
import sys

ico = Path("icon.ico").read_bytes()
images = {}
for i in range(unpack_from("<H", ico, 4)[0]):
    width, length, offset = unpack_from("<B7xII", ico, 6 + 16 * i)
    images[width or 256] = ico[offset:offset + length]
for size in (16, 32, 128, 256, 512):
    for scale in (1, 2):
        pixels = size * scale
        suffix = "@2x" if scale == 2 else ""
        path = Path(sys.argv[1]) / f"icon_{size}x{size}{suffix}.png"
        path.write_bytes(images[min(256, pixels)])
        if pixels > 256:
            subprocess.run(["sips", "-z", str(pixels), str(pixels), path], check=True)
PY
iconutil -c icns "$icons" -o "$contents/Resources/HoverLibrary.icns"
if [[ -n "${MACOS_SIGN_IDENTITY:-}" ]]; then
    codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
if [[ -n "${MACOS_NOTARY_PROFILE:-}" ]]; then
    : "${MACOS_SIGN_IDENTITY:?A Developer ID Application identity is required}"
    ditto -c -k --keepParent "$app" "$stage/submit.zip"
    xcrun notarytool submit "$stage/submit.zip" --keychain-profile "$MACOS_NOTARY_PROFILE" --wait
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
fi
codesign --verify --strict --all-architectures "$app"
ditto -c -k --keepParent "$app" "$stage/HoverLibrary-macOS.zip"
HOVERLIBRARY_MACOS_PACKAGE="$stage/HoverLibrary-macOS.zip" cargo test --release --locked --target "$host" macos_bundle_stages_only_required_files_and_cleans_up
ditto -x -k "$stage/HoverLibrary-macOS.zip" "$stage/verify"
codesign --verify --strict --all-architectures "$stage/verify/HoverLibrary.app"
lipo "$stage/verify/HoverLibrary.app/Contents/MacOS/HoverLibrary" -verify_arch arm64 x86_64
mv "$stage/HoverLibrary-macOS.zip" dist/HoverLibrary-macOS.zip
