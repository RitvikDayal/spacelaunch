#!/bin/sh
# Makes target/macos/SpaceLaunch.app from the program given, or target/release/spacelaunch.
# SIGN_AS names a certificate. Without one the app is signed for this Mac only,
# and macOS asks for its permissions again after every new build.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/macos/SpaceLaunch.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "${1:-target/release/spacelaunch}" "$app/Contents/MacOS/"
cp LICENSE NOTICE "$app/Contents/Resources/"
icons=$(mktemp -d)/spacelaunch.iconset
mkdir "$icons"
for size in 16 32 128 256; do
    sips -s format png -z $size $size installer/spacelaunch.ico --out "$icons/icon_${size}x$size.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/spacelaunch.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>com.spacelaunch.app</string>
    <key>CFBundleName</key><string>SpaceLaunch</string>
    <key>CFBundleExecutable</key><string>spacelaunch</string>
    <key>CFBundleIconFile</key><string>spacelaunch</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>SpaceLaunch listens while you hold the orb, to turn what you say into text.</string>
</dict>
</plist>
PLIST
codesign --force --sign "${SIGN_AS:--}" "$app"
codesign --verify --strict "$app"
echo "$app"
