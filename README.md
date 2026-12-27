# PhotoGrouper

A Windows desktop app that sorts a folder of phone photos and videos into
activity folders, using when and where each one was taken. It suggests the
groups, you review them, and nothing moves until you confirm.

Everything runs on your computer. There are no accounts, and the app does not
upload your photos. The one optional use of the internet is the map for checking
your home location: map images come from OpenStreetMap, which can see the area
you look at.

> **Early software.** PhotoGrouper moves and deletes files. Back up your photos,
> or try it on a copy first.

![Start screen](images/PhotoGrouper1.png)

![Reviewing suggested groups, with a preview of the move](images/PhotoGrouper2.png)

## Features

- Suggested groups based on time and location, with offline place names.
- Review before moving: rename, merge, split, and drag photos between groups.
- Screenshots and other non-camera images are set aside.
- Folder layout options, date prefixes, and a destination folder of your choice.
- A preview before every move, and a history you can undo from.
- Exact duplicate detection.
- Delete to the Recycle Bin, or permanently.
- Works with folders synced by OneDrive, Dropbox and similar services. Online-only
  files are not downloaded, moved, or deleted, and you are warned before a change
  would reach your other devices.

**Supported formats:** JPEG, HEIC, PNG, and TIFF photos; MP4, MOV, M4V, and 3GP
videos. Thumbnails come from Windows, so HEIC and video previews depend on the
codecs installed.

## How it works

1. Open a folder, with or without its subfolders.
2. Review the suggested groups and mark the good ones ready.
3. Preview the move, then confirm it.

| Key | Action |
|---|---|
| `R` | Mark the group ready and go to the next |
| `F2` | Rename the group |
| `S` / `X` | Split the group here / exclude from the move |
| `Ctrl+M` / `Ctrl+N` | Merge selected groups / new group from selected photos |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo a grouping change |
| `Del` / `Shift+Del` | Delete to the Recycle Bin / permanently |
| `F5` | Re-scan the folder |

## Build

You need Windows 10 or 11, [Rust](https://rustup.rs/), Node.js 22, and WebView2
(included with Windows 11).

```
npm --prefix ui install
npx --prefix ui tauri build
```

This produces:

- the app, `target\release\photogrouper-app.exe`
- the installer, `target\release\bundle\nsis\PhotoGrouper_<version>_x64-setup.exe`

The installer is not code-signed, so Windows SmartScreen may warn when you run it.

## Your data

Groups and names are saved under `%LOCALAPPDATA%\PhotoGrouper`, never in the
photo folder.

## Command-line report

This prints how a folder would be grouped. It only reads.

```
cargo run --release -p photogrouper-cli -- "D:\path\to\photos"
```

Options: `--sensitivity 1-5`, `--home <lat,lon>`, `--no-home`, `--no-subfolders`.

## Develop

```
npm --prefix ui run build      # before building the Rust workspace
npm --prefix ui test
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

| Folder | Contents |
|---|---|
| `crates/photogrouper-core` | Time resolution, classification, clustering. No file access |
| `crates/photogrouper-infra` | Scanning, metadata, storage, planning, moving, deleting, undo |
| `crates/photogrouper-cli` | Read-only report |
| `src-tauri` | Application shell and commands |
| `ui` | React interface |

## Release

Raise `version` in `src-tauri/tauri.conf.json` and push to `main`. GitHub Actions
builds the installer and saves it in a draft release, which you publish after
trying it. A version that already has a release is not built again.

## Credits

Place names come from [GeoNames](https://www.geonames.org/), licensed CC BY 4.0
([details](crates/photogrouper-infra/data/NOTICE.md)).

## Licence

MIT. See [LICENSE](LICENSE).
