#!/usr/bin/env bash
# Installs the APK on the emulator, launches it, and checks that it renders
# something (not a black screen) and does not crash.
set -u
APK=$(ls apk/*.apk | head -1)
adb install -r "$APK"
adb logcat -c
adb shell am start -n com.claziosi.mychess/.MainActivity
sleep 25
echo "===== logcat (app, crashes) ====="
adb logcat -d | grep -iE "mychess|miniquad|panic|FATAL|AndroidRuntime|libc  |DEBUG   " | tail -80
adb exec-out screencap -p > screen.png
python3 - <<'PY'
import struct, zlib, sys
data = open("screen.png", "rb").read()
# Minimal PNG decoder: enough to measure brightness.
pos, w, h, idat = 8, 0, 0, b""
while pos < len(data):
    n = struct.unpack(">I", data[pos:pos+4])[0]; t = data[pos+4:pos+8]; c = data[pos+8:pos+8+n]
    if t == b"IHDR": w, h, depth, ctype = struct.unpack(">IIBB", c[:10])
    if t == b"IDAT": idat += c
    pos += 12 + n
raw = zlib.decompress(idat)
bpp = 4 if ctype == 6 else 3
stride = w * bpp
prev = bytearray(stride); rows = []; i = 0
for y in range(h):
    f = raw[i]; line = bytearray(raw[i+1:i+1+stride]); i += 1 + stride
    for x in range(stride):
        a = line[x-bpp] if x >= bpp else 0; b = prev[x]; cc = prev[x-bpp] if x >= bpp else 0
        if f == 1: line[x] = (line[x] + a) & 255
        elif f == 2: line[x] = (line[x] + b) & 255
        elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
        elif f == 4:
            p = a + b - cc; pa, pb, pc = abs(p-a), abs(p-b), abs(p-cc)
            line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else cc)) & 255
    rows.append(line); prev = line
bright = sum(1 for r in rows[::4] for x in range(0, stride, bpp*4) if r[x] + r[x+1] + r[x+2] > 150)
total = len(rows[::4]) * len(range(0, stride, bpp*4))
print(f"screen {w}x{h}: {100*bright/total:.1f}% bright pixels")
sys.exit(0 if bright / total > 0.05 else 1)
PY
