# Navigator (Rust + Tauri v2)

Standalone lightweight native desktop web browser powered by Rust, Tauri v2, and native `WKWebView` (macOS).

## Features

- **Multi-tab & Multi-window browsing**: Dynamic tab strip with FLIP animations, pinned tabs, native macOS tab context menu (Pin, Duplicate, Reload, Mute, Close Others, Close Tabs to Right), drag-to-detach & merge across windows, Private Browsing windows (`⇧⌘N`), favicons, hover open-tabs popover, `⌘T` / `⌘W` / `⇧⌘T` / `Ctrl+Tab` / `⌘L` shortcuts, and middle-click / `⌘`-click background tab opening.
- **Media, PiP & Native MKV Playback**: Automatic playing-audio detection with one-click per-tab mute/unmute, native Picture-in-Picture with automatic PiP on tab switch, and built-in local `ffmpeg` MKV/HEVC/AC3/DTS-to-fMP4 HLS remuxing with keyframe-accurate seeking.
- **Extensions (`WKWebExtension` + Chrome Web Store)**: Experimental macOS 15.4+ `WKWebExtension` runtime with 1-click Chrome Web Store CRX/ZIP installation, manifest normalization, native messaging, and toolbar pinning.
- **Daily-Driver Polish**: Per-site zoom (`⌘+` / `⌘-` / `⌘0`), Web Inspector / DevTools (`⌥⌘I` + Inspect Element), Reader Mode (`⇧⌘R`), HTTPS/HTTP security indicator & friendly network error pages, Find in Page (`⌘F`), omnibox local + search suggestions, History (`⌘Y`), and Bookmarks (`⌥⌘B`) with Netscape HTML import/export.
- **Native Download Manager**: 4-way parallel Range downloader, right-click image/video/link download support, Save As prompt option, top-right download progress toast, and pop-out Downloads window (`⌘J`).
- **Browser Settings (`⌘,`)**: Search engine selection (DuckDuckGo, Google, Brave Search, Bing, Kagi), user-agent mode, default page zoom, PiP & fullscreen, site permissions (Camera, Microphone, Location, Notifications), stored website data viewer & domain clearing, tab memory limits, enforced disk cache cap, custom Home wallpaper, and download preferences.
- **Hardened & Local-First**: Strict Chrome UI CSP, ZIP central-directory Zip-Slip/symlink/zip-bomb validation, origin-verified tab bridge, atomic debounced storage, and persistent native `WKWebView` sessions.

## Run in Development

```sh
cargo run --manifest-path src-tauri/Cargo.toml
```

## Run Tests

```sh
cargo test --manifest-path src-tauri/Cargo.toml
```

## Build macOS Bundle / DMG

```sh
bash scripts/package-mac.sh
```
