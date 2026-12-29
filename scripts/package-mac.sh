#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
TAURI_DIR="$PROJECT_ROOT/src-tauri"
TAURI_CONF="$TAURI_DIR/tauri.conf.json"
ICON_ICNS="$TAURI_DIR/icons/icon.icns"
ICON_PNG="$TAURI_DIR/icons/icon.png"
DMG_BG_TIFF="$TAURI_DIR/icons/dmg-background.tiff"
DMG_BG_GEN="$SCRIPT_DIR/gen-dmg-bg.swift"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: scripts/package-mac.sh must be run on macOS." >&2
  exit 1
fi

ARCH="$(uname -m)"
PRODUCT_NAME="$(node -e "const c = require(process.argv[1]); console.log(c.productName);" "$TAURI_CONF")"
VERSION="$(node -e "const c = require(process.argv[1]); console.log(c.version);" "$TAURI_CONF")"
IDENTIFIER="$(node -e "const c = require(process.argv[1]); console.log(c.identifier);" "$TAURI_CONF")"
COPYRIGHT="$(node -e "const c = require(process.argv[1]); console.log((c.bundle && c.bundle.copyright) || '');" "$TAURI_CONF")"
MIN_MACOS="$(node -e "const c = require(process.argv[1]); console.log((c.bundle && c.bundle.macOS && c.bundle.macOS.minimumSystemVersion) || '12.0');" "$TAURI_CONF")"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
SKIP_BUILD="${SKIP_BUILD:-0}"

SAFE_NAME="$(echo "$PRODUCT_NAME" | tr ' ' '-')"
DIST_DIR="$PROJECT_ROOT/dist"
APP_BUNDLE="$DIST_DIR/${PRODUCT_NAME}.app"
DMG_PATH="$DIST_DIR/${SAFE_NAME}-${VERSION}-${ARCH}.dmg"
ZIP_PATH="$DIST_DIR/${SAFE_NAME}-${VERSION}-${ARCH}.app.zip"
CHECKSUMS_PATH="$DIST_DIR/${SAFE_NAME}-${VERSION}-${ARCH}.sha256.txt"
BIN_PATH="$TAURI_DIR/target/release/navigator"

echo "==> Packaging ${PRODUCT_NAME} v${VERSION} (${ARCH})"

# Ensure .icns exists (regenerate from icon.png if missing)
if [[ ! -f "$ICON_ICNS" ]]; then
  if [[ ! -f "$ICON_PNG" ]]; then
    echo "Error: missing app icon at $ICON_ICNS and $ICON_PNG" >&2
    exit 1
  fi
  echo "==> Generating icon.icns from icon.png..."
  TMP_ICONSET="$(mktemp -d /tmp/navigator-iconset.XXXXXX)/icon.iconset"
  mkdir -p "$TMP_ICONSET"
  for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$ICON_PNG" --out "$TMP_ICONSET/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$ICON_PNG" --out "$TMP_ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns "$TMP_ICONSET" -o "$ICON_ICNS"
  rm -rf "$(dirname "$TMP_ICONSET")"
fi

if [[ "$SKIP_BUILD" != "1" ]]; then
  echo "==> Building release binary..."
  cargo build --release --manifest-path "$TAURI_DIR/Cargo.toml"
fi

if [[ ! -x "$BIN_PATH" ]]; then
  echo "Error: release binary not found at $BIN_PATH" >&2
  exit 1
fi

echo "==> Assembling ${APP_BUNDLE}..."
mkdir -p "$DIST_DIR"
rm -rf "$APP_BUNDLE" "$DMG_PATH" "$ZIP_PATH" "$CHECKSUMS_PATH"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"

# Executable & PkgInfo
cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/${PRODUCT_NAME}"
chmod +x "$APP_BUNDLE/Contents/MacOS/${PRODUCT_NAME}"
printf 'APPL????' > "$APP_BUNDLE/Contents/PkgInfo"

# App Icon
cp "$ICON_ICNS" "$APP_BUNDLE/Contents/Resources/icon.icns"

find "$APP_BUNDLE" -name '.DS_Store' -delete

# Info.plist
cat > "$APP_BUNDLE/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Navigator Browser</string>
  <key>CFBundleExecutable</key>
  <string>${PRODUCT_NAME}</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>${IDENTIFIER}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${PRODUCT_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>LSMinimumSystemVersion</key>
  <string>${MIN_MACOS}</string>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>CFBundleURLName</key>
      <string>Web site URL</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>http</string>
        <string>https</string>
      </array>
    </dict>
  </array>
  <key>NSCameraUsageDescription</key>
  <string>Navigator requests camera access only when you explicitly grant permission to a website.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>Navigator requests microphone access only when you explicitly grant permission to a website.</string>
  <key>NSLocationWhenInUseUsageDescription</key>
  <string>Navigator requests location access only when you explicitly grant permission to a website.</string>
  <key>NSLocationUsageDescription</key>
  <string>Navigator requests location access only when you explicitly grant permission to a website.</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoadsInWebContent</key>
    <true/>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSHumanReadableCopyright</key>
  <string>${COPYRIGHT}</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

plutil -lint "$APP_BUNDLE/Contents/Info.plist" >/dev/null
xattr -cr "$APP_BUNDLE"

echo "==> Signing app bundle (identity: ${SIGN_IDENTITY})..."
if [[ "$SIGN_IDENTITY" == "-" ]]; then
  codesign --force --deep --sign - "$APP_BUNDLE"
else
  codesign --force --deep --options runtime --timestamp --sign "$SIGN_IDENTITY" "$APP_BUNDLE"
fi
codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"

echo "==> Creating DMG installer with Retina background and large icons..."
if [[ ! -f "$DMG_BG_TIFF" || "$DMG_BG_GEN" -nt "$DMG_BG_TIFF" ]]; then
  echo "==> Generating Retina DMG background..."
  TMP_BG_DIR="$(mktemp -d /tmp/navigator-dmg-bg.XXXXXX)"
  swift -module-cache-path /tmp/swift-module-cache "$DMG_BG_GEN" "$TMP_BG_DIR/bg-1x.png" "$TMP_BG_DIR/bg-2x.png"
  tiffutil -cathidpicheck "$TMP_BG_DIR/bg-1x.png" "$TMP_BG_DIR/bg-2x.png" -out "$DMG_BG_TIFF"
  rm -rf "$TMP_BG_DIR"
fi

# Detach any already-mounted volume with the same name so Finder targets our fresh RW image
if [[ -d "/Volumes/${PRODUCT_NAME}" ]]; then
  hdiutil detach "/Volumes/${PRODUCT_NAME}" -quiet || hdiutil detach "/Volumes/${PRODUCT_NAME}" -force -quiet || true
fi

DMG_STAGE="$(mktemp -d /tmp/navigator-dmg-stage.XXXXXX)"
TMP_RW_DMG="$(mktemp -u /tmp/navigator-rw.XXXXXX).dmg"
MOUNT_DIR="/Volumes/${PRODUCT_NAME}"
ATTACHED_DEV=""

cleanup_dmg() {
  if [[ -n "$ATTACHED_DEV" ]]; then
    hdiutil detach "$ATTACHED_DEV" -quiet || hdiutil detach "$ATTACHED_DEV" -force -quiet || true
  elif mount | grep -q "on ${MOUNT_DIR} "; then
    hdiutil detach "$MOUNT_DIR" -quiet || hdiutil detach "$MOUNT_DIR" -force -quiet || true
  fi
  rm -rf "$DMG_STAGE" "$TMP_RW_DMG"
}
trap cleanup_dmg EXIT

mkdir -p "$DMG_STAGE/.background"
ditto "$APP_BUNDLE" "$DMG_STAGE/${PRODUCT_NAME}.app"
ln -s /Applications "$DMG_STAGE/Applications"
cp "$ICON_ICNS" "$DMG_STAGE/.VolumeIcon.icns"
cp "$DMG_BG_TIFF" "$DMG_STAGE/.background/background.tiff"

# Compute comfortable RW size (staged size + 24 MB headroom for HFS+ metadata & .DS_Store)
STAGE_KB="$(du -sk "$DMG_STAGE" | awk '{print $1}')"
DMG_SIZE_MB=$(( (STAGE_KB / 1024) + 28 ))

hdiutil create \
  -srcfolder "$DMG_STAGE" \
  -volname "$PRODUCT_NAME" \
  -fs HFS+ \
  -fsargs "-c c=64,a=16,e=16" \
  -size "${DMG_SIZE_MB}m" \
  -format UDRW \
  "$TMP_RW_DMG" >/dev/null

ATTACH_OUT="$(hdiutil attach "$TMP_RW_DMG" -readwrite -noverify -noautoopen)"
ATTACHED_DEV="$(echo "$ATTACH_OUT" | awk '/\/Volumes\// {print $1; exit}')"
MOUNT_DIR="$(echo "$ATTACH_OUT" | awk -F'\t' '/\/Volumes\// {print $NF; exit}')"
VOL_NAME="$(basename "$MOUNT_DIR")"

# Style Finder window: 660x420 content area, 128px icons, custom Retina background, left/right layout
echo "==> Applying Finder DMG window layout..."
osascript <<APPLESCRIPT
tell application "Finder"
  tell disk "${VOL_NAME}"
    open
    delay 0.6
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {220, 140, 880, 588}
    set viewOptions to the icon view options of container window
    set arrangement of viewOptions to not arranged
    set icon size of viewOptions to 128
    set text size of viewOptions to 13
    set background picture of viewOptions to file ".background:background.tiff"
    set position of item "${PRODUCT_NAME}.app" of container window to {180, 215}
    set position of item "Applications" of container window to {480, 215}
    -- Park hidden dotfiles off-canvas so they never cover the title even if Show Hidden Files (Cmd+Shift+.) is on
    try
      set position of item ".background" of container window to {180, 900}
    end try
    try
      set position of item ".fseventsd" of container window to {330, 900}
    end try
    try
      set position of item ".VolumeIcon.icns" of container window to {480, 900}
    end try
    try
      set position of item ".Trashes" of container window to {630, 900}
    end try
    close
    open
    update without registering applications
    delay 1.5
    close
  end tell
end tell
APPLESCRIPT

# Ensure volume icon and kHasCustomIcon flag are set after Finder finishes writing .DS_Store
sleep 1
cp -f "$ICON_ICNS" "$MOUNT_DIR/.VolumeIcon.icns"
chflags hidden "$MOUNT_DIR/.background" "$MOUNT_DIR/.VolumeIcon.icns" 2>/dev/null || true
xattr -wx com.apple.FinderInfo 0000000000000000040000000000000000000000000000000000000000000000 "$MOUNT_DIR"
if command -v SetFile >/dev/null 2>&1; then
  SetFile -a C "$MOUNT_DIR" || true
fi
chmod -Rf go-w "$MOUNT_DIR" 2>/dev/null || true
sync
if [[ ! -f "$MOUNT_DIR/.DS_Store" ]]; then
  echo "Warning: Finder did not write .DS_Store to $MOUNT_DIR" >&2
fi
ls -la "$MOUNT_DIR"

hdiutil detach "$ATTACHED_DEV" -quiet
ATTACHED_DEV=""

hdiutil convert "$TMP_RW_DMG" -format UDZO -imagekey zlib-level=9 -o "$DMG_PATH" >/dev/null

echo "==> Creating .app.zip archive..."
ditto -c -k --sequesterRsrc --keepParent "$APP_BUNDLE" "$ZIP_PATH"

TAR_PATH="$DIST_DIR/${SAFE_NAME}-${VERSION}-${ARCH}.app.tar.gz"
echo "==> Creating .app.tar.gz archive (for in-app updater)..."
tar -czf "$TAR_PATH" -C "$DIST_DIR" "${PRODUCT_NAME}.app"

# Optional Apple notarization (only runs when signing with a real Developer ID and NOTARY_PROFILE is set)
if [[ "$SIGN_IDENTITY" != "-" && -n "${NOTARY_PROFILE:-}" ]]; then
  echo "==> Submitting DMG for Apple notarization (profile: ${NOTARY_PROFILE})..."
  xcrun notarytool submit "$DMG_PATH" --keychain-profile "$NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG_PATH"
  xcrun stapler staple "$APP_BUNDLE"
else
  echo "==> Skipping Apple notarization (ad-hoc build or NOTARY_PROFILE unset)."
fi

echo "==> Writing SHA-256 checksums..."
(
  cd "$DIST_DIR"
  shasum -a 256 "$(basename "$DMG_PATH")" "$(basename "$ZIP_PATH")" "$(basename "$TAR_PATH")" > "$CHECKSUMS_PATH"
)

TAR_SHA256="$(shasum -a 256 "$TAR_PATH" | awk '{print $1}')"
TAR_SIG=""
if [[ -n "${UPDATE_SIGN_KEY_PATH:-}" && -f "$UPDATE_SIGN_KEY_PATH" ]]; then
  echo "==> Signing update digest with Ed25519 key..."
  TMP_DIGEST="$(mktemp /tmp/navigator-digest.XXXXXX)"
  printf '%s' "$TAR_SHA256" | xxd -r -p > "$TMP_DIGEST"
  TAR_SIG="$(openssl pkeyutl -sign -inkey "$UPDATE_SIGN_KEY_PATH" -rawin -in "$TMP_DIGEST" | base64 | tr -d '\n')"
  rm -f "$TMP_DIGEST"
fi

PLATFORM_KEY="darwin-aarch64"
if [[ "$ARCH" == "x86_64" ]]; then
  PLATFORM_KEY="darwin-x86_64"
fi
RELEASE_URL_BASE="${RELEASE_URL_BASE:-https://github.com/harij45/Navigator-Browser/releases/download/v${VERSION}}"
LATEST_JSON_PATH="$DIST_DIR/latest.json"
node -e '
  const fs = require("fs");
  const [outPath, version, platformKey, url, sha256, sig, notes] = process.argv.slice(1);
  const entry = { url, sha256 };
  if (sig) entry.signature = sig;
  const manifest = { version, notes: notes || "", platforms: { [platformKey]: entry } };
  fs.writeFileSync(outPath, JSON.stringify(manifest, null, 2) + "\n");
' "$LATEST_JSON_PATH" "$VERSION" "$PLATFORM_KEY" "${RELEASE_URL_BASE}/$(basename "$TAR_PATH")" "$TAR_SHA256" "$TAR_SIG" "${RELEASE_NOTES:-}"

echo ""
echo "==> Release artifacts ready in $DIST_DIR:"
ls -lh "$APP_BUNDLE" "$DMG_PATH" "$ZIP_PATH" "$TAR_PATH" "$LATEST_JSON_PATH" "$CHECKSUMS_PATH"
echo ""
cat "$CHECKSUMS_PATH"
