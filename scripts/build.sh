#!/usr/bin/env bash
# Aurora Mobile — full Android APK build pipeline.
# Uses the vendored toolchain in ./toolchain (no network required).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$ROOT/toolchain"
OUT="$ROOT/build"
DIST="$ROOT/dist"

TC="$T/prebuilts-rust-android16-qpr2-release/linux-x86/1.88.0"
GCC="$(echo "$T"/x/android_prebuilts_gcc_*)"
JAVA_HOME="${JAVA_HOME_OVERRIDE:-/usr/local/lib/python3.11/dist-packages/jdk4py/java-runtime}"
JAVA="$JAVA_HOME/bin/java"
ECJ="$T/tools/ecjrepo/usr/lib/java/ecj.jar"
AJAR="$T/tools/android.jar"
AAPT2="$T/tools/aapt/package/bin/x64/linux/aapt2"
D8="$T/tools/r8/android_prebuilts_r8-lineage-17.1/buildtools/d8-master.jar"
APKSIGNER="$T/tools/wbsig/libs/apksigner/apksigner.jar"
KEY="$OUT/keystore.p12"
KEYPASS="aurora123"

export PATH="$TC/bin:$PATH"
export LD_LIBRARY_PATH="$TC/lib64:${LD_LIBRARY_PATH:-}"
export CARGO_NET_OFFLINE=true

step() { printf '\n\033[1;35m== %s ==\033[0m\n' "$*"; }

mkdir -p "$OUT" "$DIST"

# ---------------------------------------------------------------- stubs
step "1/8  linker stubs"
STUBS="$OUT/stubs"
mkdir -p "$STUBS"
for l in c dl log m unwind; do
  if [ ! -f "$STUBS/lib$l.so" ]; then
    "$GCC/bin/aarch64-linux-android-gcc" -shared -nostdlib -x c /dev/null -o "$STUBS/lib$l.so"
  fi
done

# ---------------------------------------------------------------- rust
step "2/8  rust core -> libaurora.so (aarch64-linux-android)"
cd "$ROOT/app/rust"
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$GCC/bin/aarch64-linux-android-gcc" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-nostartfiles -C link-arg=-L$STUBS" \
  cargo build --release --offline --target aarch64-linux-android
SRC_SO="$ROOT/app/rust/target/aarch64-linux-android/release/libaurora.so"
test -f "$SRC_SO"
# patchelf a pristine copy: cargo's artifact must stay untouched (patchelf is not idempotent)
cp "$SRC_SO" "$OUT/libaurora.so"
SO="$OUT/libaurora.so"

# make sure every undefined symbol resolves against the device runtime
patchelf --add-needed libc.so --add-needed libdl.so --add-needed libm.so \
         --add-needed liblog.so "$SO"

if nm -D --undefined-only "$SO" | grep -q '_Unwind'; then
  echo "ERROR: unresolved unwinder symbols (build with panic=abort)"; exit 1
fi
for sym in Java_com_aurora_browser_Rust_init Java_com_aurora_browser_Rust_onMessage \
           Java_com_aurora_browser_Rust_backRequested Java_com_aurora_browser_Rust_lifecycle; do
  nm -D --defined-only "$SO" | grep -q "$sym" || { echo "ERROR: missing export $sym"; exit 1; }
done
readelf -hW "$SO" | grep -q AArch64 || { echo "ERROR: not AArch64"; exit 1; }
echo "   $(du -h "$SO" | cut -f1)  libaurora.so  (exports OK)"

# ---------------------------------------------------------------- java
step "3/8  java shell -> classes"
rm -rf "$OUT/classes"; mkdir -p "$OUT/classes"
"$JAVA" -cp "$ECJ" org.eclipse.jdt.internal.compiler.batch.Main \
  -source 1.7 -target 1.7 -nowarn -proc:none \
  -bootclasspath "$AJAR" -classpath "$AJAR" \
  -d "$OUT/classes" $(find "$ROOT/app/java" -name '*.java')
test -f "$OUT/classes/com/aurora/browser/MainActivity.class"

# ---------------------------------------------------------------- dex
step "4/8  dex"
rm -rf "$OUT/dex" "$OUT/classes.jar"; mkdir -p "$OUT/dex"
(cd "$OUT/classes" && zip -q -r "$OUT/classes.jar" .)
"$JAVA" -cp "$D8" com.android.tools.r8.D8 --release --min-api 21 \
  --lib "$AJAR" --output "$OUT/dex" "$OUT/classes.jar" > "$OUT/d8.log" 2>&1 || {
    cat "$OUT/d8.log"; exit 1; }
grep -v '^Warning' "$OUT/d8.log" | head -20 || true
test -f "$OUT/dex/classes.dex"

# ---------------------------------------------------------------- resources
step "5/8  aapt2 resources + manifest"
"$AAPT2" compile --dir "$ROOT/app/res" -o "$OUT/res.zip"
rm -f "$OUT/base.apk"
"$AAPT2" link -o "$OUT/base.apk" -I "$AJAR" \
  --manifest "$ROOT/app/AndroidManifest.xml" \
  -A "$ROOT/app/assets" \
  "$OUT/res.zip"
"$AAPT2" dump badging "$OUT/base.apk" | head -4

# ---------------------------------------------------------------- assemble
step "6/8  assemble apk"
python3 - "$OUT" "$OUT/libaurora.so" <<'PY'
import sys, zipfile, os
out_dir, so = sys.argv[1], sys.argv[2]
base = os.path.join(out_dir, 'base.apk')
final = os.path.join(out_dir, 'unsigned.apk')
with zipfile.ZipFile(base) as src, zipfile.ZipFile(final, 'w', zipfile.ZIP_DEFLATED) as dst:
    for info in src.infolist():
        dst.writestr(info, src.read(info.filename))
    dst.write(os.path.join(out_dir, 'dex', 'classes.dex'), 'classes.dex')
    dst.write(so, 'lib/arm64-v8a/libaurora.so')
print('   assembled', final, os.path.getsize(final), 'bytes')
PY

# ---------------------------------------------------------------- sign
step "7/8  sign"
if [ ! -f "$KEY" ]; then
  python3 "$ROOT/scripts/make_key.py" "$KEY" "$KEYPASS"
fi
rm -f "$DIST"/AuroraBrowser-*.apk
"$JAVA" -jar "$APKSIGNER" sign \
  --ks "$KEY" --ks-pass "pass:$KEYPASS" --key-pass "pass:$KEYPASS" \
  --out "$DIST/AuroraBrowser-1.0.0.apk" \
  "$OUT/unsigned.apk"

step "8/8  verify"
"$JAVA" -jar "$APKSIGNER" verify --verbose "$DIST/AuroraBrowser-1.0.0.apk" | head -12
echo
echo "APK ready: $DIST/AuroraBrowser-1.0.0.apk  ($(du -h "$DIST/AuroraBrowser-1.0.0.apk" | cut -f1))"
