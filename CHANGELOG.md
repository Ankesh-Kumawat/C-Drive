# Changelog

## 0.0.4 (2026-12-25)

### Features

- Cleaned up **About and updates** page (removed unused release channel selector, download route, and problem report).
- Fixed **What's New** changelog formatting so all release notes display cleanly inside the app.

### Fixes

- Rebranded remaining Welcome and Uninstall labels to **C Drive**.

## 0.0.3 (2026-12-25)

### Features

- Rebranded app, executable (`CDrive.exe`), Windows installer (`CDrive-setup.exe`), system tray, and repository to **C Drive**.
- Added one-click **Updates** button in the sidebar footer with automatic GitHub Releases update detection and SHA-256 verification.
- Cleaned up About & Updates settings for C Drive.

## 0.0.2 (2026-12-25)

### Features

- **Upload Presets Manager**: List, create signed or unsigned presets, and delete presets in Settings -> Cloudinary.
- **Developer Snippets**: Copy `HTML <img>`, `React`, and `Flutter` image snippets in one click from the Preview Pane.
- **Move to Music**: Tag existing audio/video tracks as `audio` from the right-click menu and auto-tag new audio uploads.
- **Smart Caching**: 5-minute folder/library cache, 10-minute usage cache, and single-fetch `@videos` + `@audio` loading to minimize API calls.

### Fixes

- Removed local Windows `Favorites` folders from the sidebar and set **Drives** as the initial page.
- Fixed drag-and-drop into Smart Libraries and refreshed folder caches immediately after upload, move, or delete.

## 0.0.1 (2026-12-25)

### Features

- Initial **C Drive** release for Cloudinary: multi-account credential storage, Drives storage quota view, Smart Libraries (`Images`, `Videos`, `Music`, `Files`), direct HTTPS media streaming, and Download to PC.
