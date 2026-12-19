# Aurora Mobile 🌌

A juicy, modern mobile browser for Android with the **entire browser core written in Rust** —
tabs, history, settings, URL handling, themes and incognito logic all live in
`app/rust` (zero dependencies, 35 host unit tests), while a thin Java 7 shell owns
the WebViews and a fully custom HTML/CSS/JS chrome renders the interface.

## Features

- **Rust core** — all state and browser logic in one `cdylib` (`libaurora.so`),
  routed through a small JSON command protocol (`handle() → Vec<Act>`).
- **Beautiful UI** — glass omnibox, animated suggestions, spring-y tab switcher
  with live page thumbnails, sliding menu sheet, toasts, page progress line.
- **7 themes** — Aurora, Light, OLED black, Sunset, Forest, Cyber and Incognito,
  with per-theme system status-bar recolouring (light/dark icons).
- **Incognito** — per-tab incognito + a global incognito preference (cookie policy
  driven from Rust), incognito tabs never touch history.
- **Tabs** — stacked WebViews, session restore, close/select/switcher with
  screenshots, hardware-back ordering (overlay → webview → close tab → exit).
- **History & suggestions** — persistent history panel and omnibox suggestions,
  engines: Google / DuckDuckGo / Bing / Startpage.
- **Extras** — desktop user-agent toggle, clear-data controls, external-scheme
  intents (`mailto:`, `tel:` …), custom start page with clock and top sites.

## Layout

```
app/rust/        Rust crate `aurora` (src/{app,model,json,urlutil,jni,ffi,lib}.rs)
app/java/…       MainActivity (thin JNI shell) + Rust.java (native decls)
app/assets/      chrome UI: index.html/app.css/app.js, newtab.*
app/res/…        launcher icon, theme
app/AndroidManifest.xml
scripts/build.sh full APK pipeline (rustc → ecj → aapt2 → d8 → apksigner)
```

## Build

```bash
./scripts/build.sh          # → dist/AuroraBrowser-1.0.0.apk
```

The script uses the vendored toolchain under `toolchain/` (rustc 1.88 for
`aarch64-linux-android`, ecj, aapt2, d8, apksigner) and needs no network access.

## Test

```bash
cd app/rust && cargo test --offline   # 35 tests
```

## Install

Copy `dist/AuroraBrowser-1.0.0.apk` to an Android device (arm64, Android 5.0+)
and install. The APK is signed with a generated debug key
(`build/keystore.p12`, password `aurora123`).
