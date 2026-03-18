#!/bin/bash
# Bundle the Rust voice-assist-services-control binary into a macOS .app

set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_ROOT="$(dirname "$SCRIPT_DIR")"
APP_NAME="VoiceAssistServicesControl"
APP_DIR="$PROJECT_ROOT/$APP_NAME.app"
BUNDLE_ID="com.dzineer.voiceassistservicescontrol"

echo "Building release binary..."
cd "$SCRIPT_DIR"
cargo build --release

echo "Creating .app bundle..."
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS"
mkdir -p "$APP_DIR/Contents/Resources"

# Copy binary
cp "$SCRIPT_DIR/target/release/voice-assist-services-control" "$APP_DIR/Contents/MacOS/voice-assist-services-control"

# Generate config.json with absolute base_dir pointing to the project root
cat > "$APP_DIR/Contents/MacOS/config.json" << CONFIGJSON
{
  "base_dir": "${PROJECT_ROOT}",
  "services": [
    {
      "name": "backend",
      "cmd": ["python3", "-m", "uvicorn", "main:app", "--host", "0.0.0.0", "--port", "8000", "--reload"],
      "cwd": "backend",
      "port": 8000,
      "host": "0.0.0.0",
      "protocol": "http"
    },
    {
      "name": "frontend",
      "cmd": ["npm", "run", "dev"],
      "cwd": "frontend",
      "port": 5173,
      "host": "0.0.0.0",
      "protocol": "https"
    }
  ]
}
CONFIGJSON
echo "Generated config.json with base_dir=${PROJECT_ROOT}"

# Generate icon PNG then convert to .icns
echo "Generating app icon..."
# Use the binary itself to dump the icon, or generate via python
python3 -c "
import struct

# 64x64 icon matching icon.rs: cyan server rack on transparent bg
SIZE = 64
pixels = bytearray(SIZE * SIZE * 4)

def set_px(x, y, r, g, b, a=255):
    if 0 <= x < SIZE and 0 <= y < SIZE:
        i = (y * SIZE + x) * 4
        pixels[i:i+4] = bytes([r, g, b, a])

def fill_rect(x1, y1, x2, y2, r, g, b, a=255):
    for y in range(y1, y2+1):
        for x in range(x1, x2+1):
            set_px(x, y, r, g, b, a)

def draw_rect(x1, y1, x2, y2, r, g, b, a=255):
    for x in range(x1, x2+1):
        set_px(x, y1, r, g, b, a)
        set_px(x, y2, r, g, b, a)
    for y in range(y1, y2+1):
        set_px(x1, y, r, g, b, a)
        set_px(x2, y, r, g, b, a)

# Top server box
draw_rect(12, 8, 51, 24, 0, 212, 255)
fill_rect(13, 9, 50, 23, 6, 11, 24, 200)
fill_rect(44, 13, 47, 16, 0, 255, 136)   # green dot
fill_rect(16, 15, 38, 16, 0, 106, 128, 180)

# Bottom server box
draw_rect(12, 28, 51, 44, 0, 212, 255)
fill_rect(13, 29, 50, 43, 6, 11, 24, 200)
fill_rect(44, 33, 47, 36, 0, 212, 255)   # cyan dot
fill_rect(16, 35, 38, 36, 0, 106, 128, 180)

# Legs and base
fill_rect(18, 46, 20, 52, 0, 106, 128, 180)
fill_rect(43, 46, 45, 52, 0, 106, 128, 180)
fill_rect(14, 52, 49, 53, 0, 212, 255)

# Write raw RGBA to temp file
with open('/tmp/voice-assist-services-control_icon.rgba', 'wb') as f:
    f.write(pixels)
print('Icon pixels generated')
"

# Convert RGBA to PNG using sips (macOS built-in)
python3 -c "
import struct, zlib

SIZE = 64
with open('/tmp/voice-assist-services-control_icon.rgba', 'rb') as f:
    rgba = f.read()

def make_png(width, height, rgba_data):
    def chunk(chunk_type, data):
        c = chunk_type + data
        crc = struct.pack('>I', zlib.crc32(c) & 0xFFFFFFFF)
        return struct.pack('>I', len(data)) + c + crc

    header = b'\x89PNG\r\n\x1a\n'
    ihdr = chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 6, 0, 0, 0))

    raw_rows = b''
    for y in range(height):
        raw_rows += b'\x00'  # filter byte
        offset = y * width * 4
        raw_rows += rgba_data[offset:offset + width * 4]

    compressed = zlib.compress(raw_rows)
    idat = chunk(b'IDAT', compressed)
    iend = chunk(b'IEND', b'')

    return header + ihdr + idat + iend

png = make_png(SIZE, SIZE, rgba)
with open('/tmp/voice-assist-services-control_icon.png', 'wb') as f:
    f.write(png)
print('PNG written')
"

# Create .icns using iconutil (macOS)
ICONSET_DIR="/tmp/voice-assist-services-control.iconset"
rm -rf "$ICONSET_DIR"
mkdir -p "$ICONSET_DIR"

# sips to resize PNG into required sizes
for size in 16 32 64 128 256 512; do
    sips -z $size $size /tmp/voice-assist-services-control_icon.png --out "$ICONSET_DIR/icon_${size}x${size}.png" > /dev/null 2>&1
    double=$((size * 2))
    if [ $double -le 1024 ]; then
        sips -z $double $double /tmp/voice-assist-services-control_icon.png --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" > /dev/null 2>&1
    fi
done

iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/AppIcon.icns" 2>/dev/null || {
    echo "iconutil failed, copying PNG as fallback"
    cp /tmp/voice-assist-services-control_icon.png "$APP_DIR/Contents/Resources/AppIcon.png"
}

# Create Info.plist
cat > "$APP_DIR/Contents/Info.plist" << PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleDisplayName</key>
    <string>Voice Assist Services Control</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>voice-assist-services-control</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>LSUIElement</key>
    <true/>
</dict>
</plist>
PLIST

# Create PkgInfo
echo -n "APPL????" > "$APP_DIR/Contents/PkgInfo"

echo ""
echo "✓ Built: $APP_DIR"
echo "  Binary: $(du -h "$APP_DIR/Contents/MacOS/voice-assist-services-control" | cut -f1)"
echo ""
echo "To launch: open \"$APP_DIR\""
