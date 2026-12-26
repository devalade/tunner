#!/bin/sh
# Build Tunner.app for this Mac. Double-clicking a .tunner file opens it here.
set -eu
cd "$(dirname "$0")/.."
cargo build --release -p tunner-desktop
app=target/Tunner.app
mkdir -p "$app/Contents/MacOS"
cp target/release/tunner-desktop "$app/Contents/MacOS/tunner-desktop"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Tunner</string>
  <key>CFBundleIdentifier</key><string>app.tunner.desktop</string>
  <key>CFBundleExecutable</key><string>tunner-desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>Tunner flow</string>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>LSItemContentTypes</key><array><string>app.tunner.flow</string></array>
  </dict></array>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>app.tunner.flow</string>
    <key>UTTypeDescription</key><string>Tunner flow</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
    <key>UTTypeTagSpecification</key><dict>
      <key>public.filename-extension</key><array><string>tunner</string></array>
    </dict>
  </dict></array>
</dict></plist>
PLIST
codesign --force --sign - "$app"
echo "$app"
