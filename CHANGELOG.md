# Changelog

## [0.0.3] - 2026-12-25

### Changed
- Rebranded app, executable (`CDrive.exe`), Windows installer (`CDrive-setup.exe`), system tray, and repository to **C Drive**.
- Added one-click **Updates** button in the sidebar footer and enabled automatic GitHub Releases update detection with SHA-256 verification.
- Populated built-in **What's New** release notes.

## [0.0.2] - 2026-12-25

### Added
- **Upload Presets Manager** in Settings -> Cloudinary (list, create signed/unsigned presets, delete).
- **Preview Pane Developer Snippets** (`HTML <img>`, `React`, `Flutter`) for instant 1-click copy.
- **Move to Music (Tag Audio)** context menu action and automatic `audio` tagging on audio uploads.
- Smart caching (5m folder/library cache, 10m usage cache, single-fetch for `@videos` + `@audio`) to minimize API calls.

### Fixed
- Removed local Windows `Favorites` folders from sidebar and opened **Drives** page on fresh launch.
- Fixed drag-and-drop into Smart Libraries and refreshed folder caches immediately after upload/move/delete.

## [0.0.1] - 2026-12-25

### Added
- Initial **C Drive** release for Cloudinary: multi-account credential storage, Drives storage quota view, Smart Libraries (`Images`, `Videos`, `Music`, `Files`), direct HTTPS media streaming, and Download to PC.
