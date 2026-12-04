#!/bin/sh
# Builds the macOS launcher (Apple Silicon) and wraps it in an app bundle. Runs on a Mac with Rust
# and Apple's Command Line Tools; the GitHub workflow .github/workflows/macos.yml calls it.
#
# Output, in target/macos/:
#   Castaways Recompiled.app                the launcher as an app (what players open)
#   CastawaysLauncher-macos-arm64.zip       that app, zipped for a release
#   CastawaysLauncher-macos-arm64           the bare executable, which the launcher's self-update
#                                           downloads to replace the one inside the app
#
# The build is not signed with an Apple Developer ID: the linker's ad-hoc signature is enough to
# run on Apple Silicon, and the first start needs System Settings > Privacy & Security > Open Anyway.
set -eu

cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
target=aarch64-apple-darwin
out=target/macos
app="$out/Castaways Recompiled.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

# rust-toolchain.toml pins the Windows toolchain; on a Mac use the stable one for this target.
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
rustup target add "$target" >/dev/null
cargo build --release --target "$target"

rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/CastawaysLauncher" "$app/Contents/MacOS/CastawaysLauncher"
cp "target/$target/release/CastawaysLauncher" "$out/CastawaysLauncher-macos-arm64"

# The icon: projects/castaway/icon/castaways.png (256x256) in the sizes an .icns holds.
iconset="$out/castaways.iconset"
mkdir -p "$iconset"
for size in 16 32 64 128 256; do
    sips -z "$size" "$size" "$root/projects/castaway/icon/castaways.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
done
for size in 16 32 64 128; do
    cp "$iconset/icon_$((size * 2))x$((size * 2)).png" "$iconset/icon_${size}x${size}@2x.png"
done
rm "$iconset/icon_64x64.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/castaways.icns"
rm -rf "$iconset"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Castaways Recompiled</string>
    <key>CFBundleDisplayName</key>
    <string>Castaways Recompiled</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.notsagxyz.castaways-recompiled</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>CastawaysLauncher</string>
    <key>CFBundleIconFile</key>
    <string>castaways</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSArchitecturePriority</key>
    <array>
        <string>arm64</string>
    </array>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

# The bundle is deliberately not sealed with codesign: the self-update replaces the executable
# inside it, which would break a bundle signature. The executable keeps the linker's own ad-hoc
# signature, which is what Apple Silicon needs to run it.
(cd "$out" && ditto -c -k --keepParent "Castaways Recompiled.app" CastawaysLauncher-macos-arm64.zip)
echo "Built $app"
