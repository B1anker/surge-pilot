#!/bin/sh
# Builds the release binary, wraps it in Surge Pilot.app and packs a DMG.
set -eu
cd "$(dirname "$0")/.."

version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
name="Surge Pilot"
out=target/dmg
app="$out/root/$name.app"
dmg="$out/Surge-Pilot-$version-macos-$(uname -m).dmg"

cargo build --locked --release
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/surge-pilot "$app/Contents/MacOS/"
cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
printf 'APPL????' > "$app/Contents/PkgInfo"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleExecutable</key><string>surge-pilot</string>
  <key>CFBundleIdentifier</key><string>com.b1anker.surge-pilot</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleDisplayName</key><string>$name</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
codesign --force --sign - "$app"
ln -s /Applications "$out/root/Applications"
hdiutil create -quiet -ov -format UDZO -volname "$name $version" -srcfolder "$out/root" "$dmg"
echo "$dmg"
