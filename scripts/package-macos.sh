#!/usr/bin/env bash
# Build the app bundle. Pass --dmg to also create a drag-to-install disk image.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
binary="${MYSKILLS_BINARY:-$root/target/release/myskills}"
dist="${MYSKILLS_DIST:-$root/dist}"
icon="${MYSKILLS_ICON:-$root/assets/MySkills-Chart.icns}"
bundle="$dist/MySkills.app"
identifier=app.myskills.desktop
version="$(awk -F '"' '/^version[[:space:]]*=/ { print $2; exit }' "$root/Cargo.toml")"

fail() {
    printf 'MySkills: %s\n' "$1" >&2
    exit 1
}
[[ $# == 0 || ( $# == 1 && "$1" == "--dmg" ) ]] || fail "Usage: bash scripts/package-macos.sh [--dmg]"
[[ "$(uname -s)" == "Darwin" ]] || fail "请在 macOS 上打包"
[[ -f "$binary" && -x "$binary" ]] || fail "未找到原生程序，请先运行 cargo build --release --locked"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "无法读取应用版本"
[[ -n "$dist" && "$dist" != "/" && ! -L "$dist" ]] || fail "输出目录无效"
mkdir -p "$dist"

# Only replace a previously verified bundle built by this script.
verify_own_bundle() {
    local app="$1"
    [[ -d "$app" && ! -L "$app" ]] || fail "输出位置被占用：$app"
    [[ -z "$(find "$app" -type l -print -quit)" ]] || fail "目标应用包含外部链接，已保留原件"
    [[ -f "$app/Contents/Resources/MySkills.bundle" ]] || fail "未识别的应用，已保留原件"
    [[ "$(cat "$app/Contents/Resources/MySkills.bundle")" == "$identifier" ]] || fail "应用标记不符"
    [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" == "$identifier" ]] || fail "应用标识不符"
    /usr/bin/codesign --verify --strict --deep "$app" || fail "应用签名校验失败，已保留原件"
    local extra
    extra="$(find "$app" -mindepth 1 \
        ! -path "$app/Contents" \
        ! -path "$app/Contents/Info.plist" \
        ! -path "$app/Contents/MacOS" \
        ! -path "$app/Contents/MacOS/MySkills" \
        ! -path "$app/Contents/Resources" \
        ! -path "$app/Contents/Resources/MySkills.bundle" \
        ! -path "$app/Contents/Resources/MySkills.icns" \
        ! -path "$app/Contents/_CodeSignature" \
        ! -path "$app/Contents/_CodeSignature/CodeResources" -print -quit)"
    [[ -z "$extra" ]] || fail "已有应用包含未识别内容，已保留原件"
}
if [[ -e "$bundle" || -L "$bundle" ]]; then
    verify_own_bundle "$bundle"
fi
stage="$(mktemp -d "$dist/.myskills-package.XXXXXXXX")"
app="$stage/MySkills.app"
cleanup_stage() {
    if [[ -d "$stage/previous.app" && ! -e "$bundle" && ! -L "$bundle" ]]; then
        mv "$stage/previous.app" "$bundle" || return
    fi
    if [[ ! -e "$stage/previous.app" ]]; then
        rm -rf "$stage"
    fi
}
trap cleanup_stage EXIT
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/MySkills"
printf '%s\n' "$identifier" > "$app/Contents/Resources/MySkills.bundle"
icon_entry=""
if [[ -f "$icon" ]]; then
    install -m 644 "$icon" "$app/Contents/Resources/MySkills.icns"
    icon_entry='<key>CFBundleIconFile</key><string>MySkills.icns</string>'
fi
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
    <key>CFBundleExecutable</key><string>MySkills</string>
    <key>CFBundleIdentifier</key><string>$identifier</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleName</key><string>MySkills</string>
    <key>CFBundleDisplayName</key><string>MySkills</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
    $icon_entry
</dict></plist>
PLIST
/usr/bin/plutil -lint "$app/Contents/Info.plist"
/usr/bin/codesign --force --sign - --timestamp=none "$app"
verify_own_bundle "$app"
if [[ "${1:-}" == "--dmg" ]]; then
    image="$dist/MySkills-macOS.dmg"
    [[ ! -L "$image" && ( ! -e "$image" || -f "$image" ) ]] || fail "Invalid disk image destination"
    # Build from an isolated folder. dist may also contain unrelated files.
    mkdir "$stage/volume"
    /usr/bin/ditto --norsrc --noextattr --noacl "$app" "$stage/volume/MySkills.app"
    ln -s /Applications "$stage/volume/Applications"
    if [[ -f "$icon" ]]; then
        install -m 644 "$icon" "$stage/volume/.VolumeIcon.icns"
        xcrun SetFile -a C "$stage/volume"
    fi
    hdiutil create -quiet -fs HFS+ -volname MySkills -format UDZO -nospotlight \
        -srcfolder "$stage/volume" "$stage/MySkills-macOS.dmg"
    hdiutil verify -quiet "$stage/MySkills-macOS.dmg"
fi
if [[ -e "$bundle" || -L "$bundle" ]]; then
    verify_own_bundle "$bundle"
    mv "$bundle" "$stage/previous.app"
fi
mv "$app" "$bundle"
if [[ "${1:-}" == "--dmg" ]]; then
    mv "$stage/MySkills-macOS.dmg" "$image"
    printf 'Created %s\n' "$image"
fi
if [[ -d "$stage/previous.app" ]]; then
    rm -rf "$stage/previous.app"
fi
printf '已打包并验证本地签名：%s\n' "$bundle"
