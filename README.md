# Cloudinary Manager

Fast desktop media manager for Cloudinary on Windows, built with Rust and GPUI (forked from [Arke](https://github.com/Koimsurai/Arke) under AGPL-3.0).

## Features
- **Multi-account Cloudinary connection** (Cloud name, API key, API secret stored locally in Windows Credential Manager)
- **Drives & Storage Quota view** with per-account storage & credits progress
- **Smart Libraries** (`Images`, `Videos`, `Music`, `Files`) + full folder browsing & dual-pane / multi-tab navigation
- **In-app Quick Look** viewer & media player for images, videos, audio, PDFs, text/code, and fonts
- **Direct Upload, Rename, Delete, Copy URL & Copy Optimized URL (`f_auto,q_auto`)**

## Build & Run
```powershell
cargo run -p arke-app
```

## License
Licensed under **AGPL-3.0-only**. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
