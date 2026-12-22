set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" = "Linux x86_64" ]] || { echo "Run on x86-64 Linux." >&2; exit 1; }
export CARGO_TARGET_DIR="$PWD/target"
version=$(awk -F '"' '/^version = "/ {print $2; exit}' Cargo.toml)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
if [[ "${GITHUB_REF_TYPE:-}" = tag ]]; then
    [[ "$GITHUB_REF_NAME" = "v$version" ]]
fi

cargo test --release --locked
cargo fmt --check
cargo clippy --all-targets --all-features --locked -- -D warnings
stage=$(mktemp -d "$PWD/target/linux.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
cp -R src fonts build.rs icon.ico Cargo.toml Cargo.lock "$stage/"
cargo build --release --locked --features isolated --manifest-path "$stage/Cargo.toml"
cp target/release/hoverlibrary "$stage/Rust Trial"
HOVERLIBRARY_TRIAL="$stage/Rust Trial" LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a cargo test --release --locked trial_ -- --ignored --nocapture
cargo build --release --locked
mkdir -p "$stage/HoverLibrary" dist
install -m755 target/release/hoverlibrary "$stage/HoverLibrary/HoverLibrary"
cp fonts/Inter-OFL.txt fonts/OpenSans-OFL.txt "$stage/HoverLibrary/"
(cd "$stage" && zip -qr HoverLibrary-Linux-x86_64.zip HoverLibrary)
mv "$stage/HoverLibrary-Linux-x86_64.zip" dist/HoverLibrary-Linux-x86_64.zip
