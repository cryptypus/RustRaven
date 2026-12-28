# Release

## Build

```powershell
cd desktop
pnpm tauri build
```

The installer is written to `target\release\bundle\nsis`. It installs for the current user, without administrator rights. If WebView2 is missing, which is possible on Windows 10, it downloads it from Microsoft.

Use one version number in `Cargo.toml` and `desktop/package.json`.

## Signing

The installer is **not signed**, so Windows SmartScreen warns about an unknown publisher. Signing needs a code signing certificate. Nothing else has to change: set `bundle.windows.certificateThumbprint`, `digestAlgorithm` (`sha256`) and `timestampUrl`, or `signCommand` for a cloud service, in `desktop/src-tauri/tauri.conf.json`. Keep the certificate and its password out of the project folder.

## Updates

RustRaven does not look for updates. Installing a newer version over an older one keeps settings and data. At its first start the new version copies the database to `rustraven.db.before-update` before changing it.

## Going back

An older version refuses to open a database that a newer one has changed, and leaves it as it is.

1. Close RustRaven and install the older version.
2. In `%LOCALAPPDATA%\RustRaven`, move `rustraven.db`, `rustraven.db-wal` and `rustraven.db-shm` to another folder.
3. Rename `rustraven.db.before-update` to `rustraven.db`.

What was recorded since the update is only in the files you moved.

## Removing

Uninstalling removes the program. Its data stays in `%LOCALAPPDATA%\RustRaven` until you delete that folder.
