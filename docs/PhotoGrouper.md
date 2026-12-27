# PhotoGrouper — Software Requirements and Technical Specification

| | |
|---|---|
| **Status** | Draft 1, for review |
| **Date** | 2026-12-24 |
| **Platform** | Windows 11 desktop (Windows 10 22H2 best effort) |
| **Implementation status** | Core engine and review, moving, and undo built; not tuned on real photos, not released ([section 18.3](#183-implementation-status)) |

## How to read this document

Requirement keywords:

- **MUST**: mandatory. A release that lacks it is not acceptable.
- **SHOULD**: recommended. Omit only with a documented reason.
- **MAY**: optional.

Each requirement has an ID (for example `FR-SCAN-01`). The **Phase** column refers to [section 18](#18-recommended-development-phases). **MVP** means Phases 0–3.

Claims marked **[VALIDATE]** are assumptions about Windows, OneDrive, or third-party behaviour that have not been tested. They MUST be verified by a prototype before code depends on them. All are collected in [section 20.2](#202-assumptions-requiring-validation).

Numeric thresholds and performance figures are starting values and targets, not measurements.

---

## 1. Executive Summary

PhotoGrouper is a local Windows desktop application that organizes large photo collections into activity folders such as trips, outings, and events. It reads photo and video metadata, proposes groups based on when and where photos were taken, lets the user review and correct those groups visually, and then moves files into named subfolders of the opened folder after explicit confirmation.

Key decisions:

| Area | Recommendation |
|---|---|
| Language | Rust for all application logic; TypeScript for the interface |
| UI | Tauri 2 (WebView2) with React |
| Clustering | Custom two-level segmentation: adaptive time–distance *sessions*, then home-aware *activity* merging |
| Persistence | JSON files in `%LOCALAPPDATA%`; no database |
| Destination | Subfolders inside the folder the user opens, or inside a destination folder the user chooses, including on another drive |
| File safety | Journaled, never-overwrite move engine with undo |
| Network | None required. No telemetry. No photo or location data leaves the machine |

The MVP delivers: scan, metadata extraction, clustering, review and editing, folder naming, dry-run preview, safe move, and undo.

## 2. Problem Statement

Sync services such as OneDrive, Dropbox, iCloud, Google Drive or Windows Phone Link bring photos from a phone into one folder or a date-based tree on the computer. This suits backup but not memory: people recall photos by activity ("the camping weekend", "the school play"), not by upload month.

Activities have temporal and geographical structure, but no single rule captures it:

- A camping weekend spans several days within a small area.
- A vacation covers several locations over consecutive days.
- Two unrelated activities can happen on the same day, far apart.
- Visits to the same place on different dates are usually separate activities.

Sorting thousands of photos by hand is slow and error-prone. PhotoGrouper proposes the structure; the user decides.

## 3. Project Goals and Non-Goals

### 3.1 Goals

| ID | Goal | How success is measured |
|---|---|---|
| G1 | Minimize manual organizing effort | A user organizes 5,000 photos in under 30 minutes of active time |
| G2 | Suggest useful groups | ≥ 80% of suggested activities need no split or merge on labelled test libraries |
| G3 | Never lose or damage a photo | Zero data loss across fault-injection tests |
| G4 | Keep the user in control | No file changes without a reviewed plan and explicit confirmation |
| G5 | Work fully offline | All core functions pass with networking disabled |

G1 and G2 are targets to validate with real libraries.

### 3.2 Non-Goals

PhotoGrouper is **not**:

- A photo editor or a general photo viewer or library manager.
- A backup or sync tool. Users SHOULD have a backup; the app says so before the first move.
- A cloud service. There are no accounts and no server.
- A content-recognition tool in the MVP (no face, object, or scene recognition).
- A deduplication or cleanup tool. It MUST NOT choose photos to delete; it deletes only what the user selects and confirms ([section 5.5](#55-deleting)).
- A metadata writer. It MUST NOT modify the contents of image files.
- A background watcher that organizes new photos automatically.

## 4. Target Users and Primary Use Cases

### 4.1 Users

| Persona | Description | Needs |
|---|---|---|
| Family archivist (primary) | Has years of phone photos in a synced folder, such as OneDrive Camera Roll or Dropbox Camera Uploads; comfortable with Explorer, not technical | Clear suggestions, safety, undo |
| Event volunteer | Organizes scouting, school, or club events; receives photos from several people | Multiple cameras, clock correction |
| Enthusiast | Uses a camera without GPS plus a phone | Time-based grouping, location borrowing |

### 4.2 Primary use cases

- **UC1** Organize a multi-year backlog.
- **UC2** Organize the latest month or trip.
- **UC3** Separate one weekend into its distinct activities.
- **UC4** Merge photos from a camera and a phone into one event.
- **UC5** Undo a move that produced the wrong structure.

### 4.3 Representative workflows

**W1 — Backlog (UC1)**

1. Choose `OneDrive\Pictures\Camera Roll`, include subfolders.
2. The app reports: 12,480 photos; 1,902 without GPS; 640 online-only.
3. The user chooses how to treat online-only files ([section 10.6](#106-synced-folders-and-cloud-placeholder-files)).
4. The app scans, then asks the user to confirm the detected home area.
5. The app shows suggested activities by year, low-confidence ones flagged.
6. The user names, merges, and splits groups. Work is saved continuously and may span several sittings.
7. The user marks a subset "ready", previews the folder tree, and confirms.
8. Files move. A summary offers **Open folder** and **Undo**.

**W2 — One busy Saturday (UC3)**

1. The app proposes "Soccer game" (09:00–11:00, park) and "Birthday dinner" (17:00–21:00, 40 km away).
2. Three photos taken in the car between them appear in **Needs review**.
3. The user drags two into the dinner group and excludes one.

**W3 — Camera plus phone (UC4)**

1. The app notices the camera has no time zone and appears offset from the phone by about one hour.
2. The user accepts a −1 h correction for that camera. No file is modified.
3. Camera photos merge into the matching activities and borrow approximate locations from phone photos.

**W4 — Undo (UC5)**

1. The user opens **History**, selects yesterday's operation, and chooses **Undo**.
2. The app shows what will move back and lists anything that has changed since.
3. On confirmation, unchanged files return to their original paths.

## 5. Functional Requirements

### 5.1 Source selection and scanning

| ID | Requirement | Level | Phase |
|---|---|---|---|
| FR-SCAN-01 | Select a source folder through the system folder picker | MUST | 1 |
| FR-SCAN-02 | Include subfolders, on by default, with a toggle | MUST | 1 |
| FR-SCAN-03 | Support JPEG, HEIC/HEIF, PNG, TIFF | MUST | 1 |
| FR-SCAN-04 | Support common RAW formats (DNG, CR2, CR3, NEF, ARW, ORF, RW2) for metadata, using embedded previews for thumbnails | SHOULD | 4 |
| FR-SCAN-05 | Skip hidden and system folders, and do not follow reparse-point directories (junctions, symlinks) | MUST | 1 |
| FR-SCAN-06 | Skip configured folders, and folders PhotoGrouper created in earlier runs | MUST | 1 |
| FR-SCAN-07 | Show progress and allow cancel; a cancelled scan keeps completed results | MUST | 1 |
| FR-SCAN-08 | Rescan incrementally, re-reading only files whose size or modification time changed | SHOULD | 2 |
| FR-SCAN-09 | Report unsupported, unreadable, and corrupted files in a list; continue scanning | MUST | 1 |
| FR-SCAN-10 | Associate companion files with their primary photo ([section 7.5](#75-companion-files)) | MUST | 1 |
| FR-SCAN-11 | Support MP4, MOV, M4V, and 3GP videos, grouped and moved with the photos ([section 7.6](#76-videos)) | MUST | 1 |

Note that FR-SCAN-05 must not skip cloud placeholders, which are also reparse points on files. The rule applies to **directory junctions and symlinks**; identify them by reparse tag, not by the attribute alone.

**Acceptance**

- Scanning a fixture tree of every supported format plus corrupted and unsupported files completes without a crash, and every file is accounted for as *indexed*, *companion*, *ignored*, or *error*.
- A scan changes no source file's content, name, or timestamps.

### 5.2 Clustering

| ID | Requirement | Level | Phase |
|---|---|---|---|
| FR-CLU-01 | Group photos into suggested activities using time and location | MUST | 1 |
| FR-CLU-02 | Offer a sensitivity control with at least five steps | MUST | 2 |
| FR-CLU-03 | Recompute without rereading files | MUST | 1 |
| FR-CLU-04 | Preserve user edits when recomputing: user-edited clusters are locked | MUST | 2 |
| FR-CLU-05 | Give each cluster a confidence level with plain-language reasons | MUST | 2 |
| FR-CLU-06 | Put unclassifiable photos in **Needs review**, never silently into a group | MUST | 2 |
| FR-CLU-07 | Produce identical results for identical input and settings | MUST | 1 |

**Acceptance**: the scenarios in [section 17.3](#173-clustering-validation) pass.

### 5.3 Review and organization

| ID | Requirement | Level | Phase |
|---|---|---|---|
| FR-ORG-01 | Show clusters with representative thumbnails, count, date range, place, and confidence | MUST | 2 |
| FR-ORG-02 | Preview photos in a cluster, with full-size view, including HEIC and TIFF ([section 12.5.1](#1251-full-size-previews)) | MUST | 2 |
| FR-ORG-03 | Rename clusters | MUST | 2 |
| FR-ORG-04 | Merge two or more clusters | MUST | 2 |
| FR-ORG-05 | Split a cluster at a chosen photo, or by selection | MUST | 2 |
| FR-ORG-06 | Move selected photos between clusters (drag-and-drop and keyboard) | MUST | 2 |
| FR-ORG-07 | Exclude photos or clusters from the operation | MUST | 2 |
| FR-ORG-08 | Create an empty custom cluster and add photos to it | MUST | 2 |
| FR-ORG-09 | Multi-level undo and redo of review edits | MUST | 2 |
| FR-ORG-10 | Autosave all edits and restore them on relaunch | MUST | 2 |
| FR-ORG-11 | Correct the clock or time zone for a camera or selection (stored in the app only) | SHOULD | 4 |
| FR-ORG-12 | Manually assign a location to a cluster | MAY | 4 |

**Acceptance**

- Each edit is reversible with Ctrl+Z.
- After forcibly terminating the app, all edits made more than 2 seconds earlier are present on relaunch.
- Changing sensitivity leaves locked clusters unchanged.

### 5.4 Folder assignment and movement

| ID | Requirement | Level | Phase |
|---|---|---|---|
| FR-FILE-01 | Suggest a folder name per cluster from dates and place | MUST | 3 |
| FR-FILE-02 | Create the group folders, using a folder structure template, inside the opened folder by default or inside a destination folder the user chooses, on any local or mapped drive ([section 9.6](#96-folder-naming)) | MUST | 3 |
| FR-FILE-03 | Preview the resulting tree with per-file conflicts and warnings (dry run) | MUST | 3 |
| FR-FILE-04 | Move files only after explicit confirmation of that preview | MUST | 3 |
| FR-FILE-05 | Never overwrite an existing file | MUST | 3 |
| FR-FILE-06 | Journal every file operation before performing it | MUST | 3 |
| FR-FILE-07 | Recover safely from an interrupted operation | MUST | 3 |
| FR-FILE-08 | Undo a completed or partial operation | MUST | 3 |
| FR-FILE-09 | Cancel a running operation between files | MUST | 3 |
| FR-FILE-10 | Export the plan and the result log as CSV | SHOULD | 4 |
| FR-FILE-11 | Offer a copy mode that leaves originals in place | SHOULD | 4 |
| FR-FILE-12 | Option to prefix each subfolder name with the date the photos were taken, with defined handling for multiple days ([section 9.6.1](#961-date-prefix)) | MUST | 3 |

**Acceptance**: see [section 11.6](#116-acceptance-criteria).

### 5.5 Deleting

| ID | Requirement | Level | Phase |
|---|---|---|---|
| FR-DEL-01 | Delete selected photos and videos, from the selection bar, the context menu, or the `Delete` key (`Shift+Delete` starts on permanent) | MUST | 3 |
| FR-DEL-02 | Offer the Recycle Bin (default) or permanent deletion. Permanent deletion needs an extra acknowledgement that it cannot be undone | MUST | 3 |
| FR-DEL-03 | Before anything is deleted, list every file that will go, companions included. A companion shared with a photo that stays is kept | MUST | 3 |
| FR-DEL-04 | A file that cannot go to the Recycle Bin MUST be left in place, never erased instead | MUST | 3 |
| FR-DEL-05 | Skip files that changed after the preview, and never delete online-only files | MUST | 3 |
| FR-DEL-06 | Record each file in the folder's `deletions.log` in app data before deleting it | MUST | 3 |

Deletion is not part of History and cannot be undone by PhotoGrouper. Files in the Recycle Bin are restored from Windows. In a synced folder the preview names the service and says the files are also removed from other devices. Deletion is refused while a move is unfinished. It clears the review undo history, not the groups or names.

**Acceptance**: only the listed files are removed; on a network share, recycling leaves the file and says why; a file edited after the preview survives.

## 6. Non-Functional Requirements

| ID | Category | Requirement | Level |
|---|---|---|---|
| NFR-01 | Responsiveness | The UI thread is never blocked for more than 100 ms; all I/O and computation run in the background | MUST |
| NFR-02 | Scale | Handle 50,000 photos; degrade gracefully at 100,000 | MUST |
| NFR-03 | Performance | Meet the targets in [section 15](#15-performance-and-scalability-considerations) | SHOULD |
| NFR-04 | Reliability | No single bad file can crash or stall the app | MUST |
| NFR-05 | Data safety | No data loss under process kill, power loss, disk full, or lost drive during a move | MUST |
| NFR-06 | Offline | All core functions work without a network | MUST |
| NFR-07 | Privacy | No telemetry or upload by default | MUST |
| NFR-08 | Accessibility | Full keyboard operation, screen reader names, high contrast, text scaling; confidence is never shown by colour alone | MUST |
| NFR-09 | Usability | A first-time user completes scan → review → move without documentation | SHOULD |
| NFR-10 | Localization | UI strings in resource files; culture-aware dates in the UI. Ship English first | SHOULD |
| NFR-11 | Maintainability | Core logic has no UI dependency and is unit-testable | MUST |
| NFR-12 | Installation | Per-user install, no administrator rights | SHOULD |

## 7. Metadata Extraction Strategy

### 7.1 Library

**Recommendation:** the [`nom-exif`](https://docs.rs/crate/nom-exif) crate behind a `MetadataReader` trait. It is written in Rust, reads JPEG, HEIC/HEIF, PNG, TIFF, and some RAW formats, and only needs read access.

| Alternative | Advantage | Why not the default |
|---|---|---|
| `kamadak-exif` | Small, established EXIF reader | Narrower feature set; compare in Phase 0 |
| Windows Property System (via the `windows` crate) | Built in; may read cloud placeholders cheaply **[VALIDATE]** | Fewer fields; HEIC and RAW depend on installed codecs |
| ExifTool (external process) | Broadest format coverage | Ships a separate runtime; process management; licence review needed |

Phase 0 MUST confirm, on real files from several devices, that the chosen crate returns every field in 7.2, including `OffsetTimeOriginal`, and XMP dates **[VALIDATE]**. ExifTool MAY be added later as an optional fallback for files the primary reader cannot parse.

### 7.2 Fields

| Field | Source |
|---|---|
| Capture time | `DateTimeOriginal`, `SubSecTimeOriginal` |
| UTC offset | `OffsetTimeOriginal` |
| GPS time (UTC) | `GPSDateStamp` + `GPSTimeStamp` |
| Location | `GPSLatitude`, `GPSLongitude`, refs; altitude |
| Device | `Make`, `Model`, body serial number if present |
| Image | Width, height, orientation |
| File | Path, size, created and modified times, attributes |

Invalid values MUST be treated as absent: coordinates of exactly (0, 0) or out of range, dates before 1990 or more than one day in the future, and all-zero timestamps.

### 7.3 Effective capture time

Each photo gets an effective time, a **source**, and a **reliability** rank. The first available source wins:

| Rank | Source | Reliability |
|---|---|---|
| 1 | EXIF original time with offset, or with GPS UTC time | High |
| 2 | EXIF original time without offset | Good (local wall-clock) |
| 3 | Date parsed from the file name (`IMG_20240315_142233`, `PXL_…`, `Screenshot_…`) | Medium |
| 4 | XMP or other embedded creation date | Medium |
| 5 | File modification time | Low |
| 6 | File creation time | Very low (often the download or sync time) |

Store both **local time** (for display and folder names) and **UTC** (for ordering and gaps).

To derive UTC when no offset exists, in order:

1. GPS UTC time, if it differs from local time by a plausible offset (a multiple of 15 minutes, within −12 to +14 hours).
2. The time zone at the photo's coordinates (offline lookup, for example the `tzf-rs` crate).
3. The offset of the nearest-in-time photo from the same device that has one.
4. The computer's time zone, flagged as assumed.

Ranks 5 and 6 MUST NOT be used to place a photo automatically when other photos have better data. Such photos go to **Needs review** with the time shown as uncertain.

### 7.4 Source classification

Label each image **Camera**, **Screenshot**, **Downloaded/received**, or **Unknown**. Signals:

- No camera make and model.
- File name patterns (`Screenshot*`, its Spanish, Portuguese, French and German equivalents such as `Captura de pantalla*`, and messaging app patterns such as `IMG-YYYYMMDD-WA####`).
- An EXIF user comment reading `Screenshot`, as iOS writes.
- A folder named `Screenshots`, for files with no camera make and model.
- `Screenshot` anywhere in the file name of a file that records no capture date and no location.
- PNG format with dimensions matching common screen sizes.
- No EXIF at all with a small resolution.

Screenshots and screen recordings are placed in a **Screenshots** tray, and downloads in a **Not from a camera** tray. Both are under **Set aside**, are excluded by default, and their photos can be added to any cluster. Classification is a heuristic and MUST be overridable.

### 7.5 Companion files

These move, and are undone, together with their primary photo:

- RAW + JPEG with the same base name in the same folder.
- Live Photo or motion video (`.mov`, `.mp4`, `.m4v`, `.3gp`) with the same base name as a still.
- Sidecars: `.xmp`, `.aae`, `.thm`.

A group whose files disagree (for example, same name but capture times more than a few seconds apart) is not paired and is flagged. This check is not built yet: a video is paired by name and folder alone.

### 7.6 Videos

A video with no still of the same name beside it is an item of its own: it is clustered, reviewed, named, moved, and undone exactly like a photo. Counts in the interface say "photos" and "videos" separately.

- **Time.** The movie header holds UTC, so local time is derived from the location's time zone, or else the computer's (flagged as assumed). Apple's `com.apple.quicktime.creationdate` carries its own offset and is preferred. An empty header time is treated as absent.
- **Location.** Read from Apple's `com.apple.quicktime.location.ISO6709` or Android's `udta/©xyz`.
- **Classification.** Screen recordings go to **Not from a camera**; messaging-app videos (`VID-…-WA…`) are received files.
- **Thumbnail.** From the Windows Shell, with a play mark on the tile.
- **Preview.** Played in the app, served by photo ID with range requests. Formats the web view cannot decode (often HEVC without the Windows extension) offer **Open in player**, which uses the user's default player.
- **Online-only** videos are never downloaded, played, or moved.

## 8. Intelligent Clustering Strategy

### 8.1 Approaches evaluated

| Approach | How it works | Advantages | Limitations | Cost | Verdict |
|---|---|---|---|---|---|
| Fixed time gap | New group when the gap exceeds T | Trivial, predictable | One T cannot fit both a party and a vacation; ignores place | O(n log n) | Baseline for comparison only |
| Adaptive time gap (as in PhotoTOC) | Threshold depends on the surrounding gaps | Adapts to shooting rhythm | Ignores place | O(n·w) | Ideas reused |
| DBSCAN | Density clusters with radius ε | Finds arbitrary shapes, marks noise | Single ε; needs a combined time–space metric | O(n log n) indexed, O(n²) worst | Used only for place detection |
| ST-DBSCAN | DBSCAN with separate time and space radii | Designed for spatio-temporal data | Two fixed radii; chains long periods near home into one blob | Similar | Rejected as primary |
| HDBSCAN | Hierarchical density clustering | No global ε; stability scores | Harder to explain; results shift when data is added; less mature Rust libraries; often O(n²) | Higher | Possible later experiment |
| Agglomerative hierarchical | Merge closest pairs | Sensitivity maps to a cut height | O(n²) memory and time without time-order constraints | High | Rejected |
| K-means / GMM | Partition into k groups | Fast | k is unknown; poor fit | Low | Rejected |
| Supervised or embedding-based | Learned model | Can use image content | Needs training data, heavy, opaque | High | Future |

### 8.2 Recommendation

Use a custom, deterministic, two-level algorithm. It exploits the fact that photos are ordered in time, can explain every boundary in plain language, and is fast enough to rerun interactively.

```
photos ──► prepare ──► Level 1: sessions ──► Level 2: activities ──► confidence
                       (hours)               (days, trips)
```

A **session** is a continuous stretch of shooting. An **activity** is one or more sessions and is what the user sees and names.

### 8.3 Step 0: Prepare

1. Separate out non-camera images and photos without a reliable time.
2. Sort the rest by UTC time, then path.
3. Detect **significant places**: run DBSCAN on coordinates (starting ε = 200 m) and count distinct days per place.
4. Propose **home** as the place with the most distinct days. The user MUST be able to confirm, change, or add homes (people move), or skip.

### 8.4 Step 1: Sessions

Process photos in time order, keeping a small set of **open sessions** (not only the previous one). This handles two people or devices shooting in different places at the same time.

For photo *p* and each open session *S*:

```
Δt = p.utc − S.lastPhoto.utc
d  = haversine distance from p to the nearest of S's last 20 located photos

T  = clamp(8 × median(S's recent gaps), 0.5·T0, 2·T0)     // adaptive
     (use T0 while S has fewer than 5 gaps)
D  = D0, increased while S is moving (see below)

cost(p, S) = Δt / T + d / D          // d term omitted if either side has no location
```

- Join the open session with the lowest cost if that cost ≤ 1.5; otherwise start a new session.
- **Burst rule:** Δt ≤ 2 minutes from the same device always joins that device's session, unless the implied speed is impossible (which indicates bad data and is flagged).
- **Movement rule:** while a session shows steady travel (hike, road trip), D is at least `speed × Δt × 1.5`, with speed estimated from recent points and capped at 150 km/h.
- **Impossible travel:** if reaching *p* from S would need more than 900 km/h, *p* cannot join S.
- A session closes when Δt exceeds 2·T0.

Ties are broken by lowest cost, then same device, then earliest session.

### 8.5 Step 2: Activities

Consider adjacent sessions in time order and merge them when the rules below allow. Let *away* mean more than R_home from every home.

| Situation | Result |
|---|---|
| Both away, gap ≤ G_trip, no at-home photo between, and the chain of such sessions spans at least two calendar days | Merge (camping trip, touring vacation) |
| A return home lies between them | Do not merge |
| Both at home, different calendar days | Do not merge |
| Same day, same place, gap ≤ 2·T0 | Merge |
| Same place, gap > G_trip | Never merge (repeat visit) |
| Either session lacks location | Do not auto-merge across days; offer "Merge?" as a suggestion |

The merge rules apply transitively, so a ten-day vacation becomes one activity. An activity longer than 21 days is flagged for review.

The two-day condition keeps separate outings on one day apart, such as a morning game and an evening dinner 40 km away. Sessions that would need more than 900 km/h to link are not merged.

If no home is known, chain only sessions within R_trip of each other and report that trip detection is limited.

### 8.6 Sensitivity

One slider changes these parameters together. Step 3 is the default.

| Step | Label | T0 | D0 | G_trip | R_trip | R_home |
|---|---|---|---|---|---|---|
| 1 | Fewest, largest groups | 12 h | 10 km | 60 h | 150 km | 40 km |
| 2 | Larger | 8 h | 5 km | 48 h | 100 km | 40 km |
| 3 | **Balanced** | 4 h | 2 km | 36 h | 50 km | 30 km |
| 4 | Finer | 2 h | 1 km | 20 h | 25 km | 20 km |
| 5 | Many small groups | 1 h | 0.3 km | Off | Off | 10 km |

These values, and the constants 8, 1.5, and 900 km/h, are untuned starting points. They MUST live in one configuration object and be tuned against labelled libraries in Phase 1. "Off" means Step 2 performs only the same-day merge.

### 8.7 Photos without location

1. They participate in Step 1 on time alone.
2. If such a photo falls between two located photos in the same session that are close in time (≤ 30 minutes) and space (≤ D0), give it an **inferred** location, marked as such. Inferred locations are never written to files.
3. A photo with no location that could belong to two concurrent sessions equally (cost difference < 0.25) goes to **Needs review** with both offered.
4. A library with no GPS at all works as pure adaptive time clustering, with confidence capped at Medium.

### 8.8 Confidence and ambiguity

Confidence is derived from named factors, not a probability:

| Factor | Lowers confidence when |
|---|---|
| Boundary margin | Cost at a boundary, or a join inside the group, is close to 1.5 (1.2–1.8) |
| Location coverage | Fewer than half the photos have real GPS |
| Time reliability | Any photo uses rank 3 or lower |
| Size | Only 1–2 photos |
| Span | Activity longer than 14 days, or a touring merge without travel evidence |
| Conflicts | Impossible travel, or suspected device clock error |

**High**: no factor applies. **Medium**: one applies. **Low**: two or more, or a conflict. The UI shows the reasons, for example "Only 3 of 41 photos have a location".

Single photos with no close neighbour are collected in a **Loose photos** group rather than producing hundreds of one-photo folders. The user can promote any of them.

### 8.9 Clock error detection

For each pair of devices whose photos overlap in time, compare located photos taken close together. A consistent offset (for example, near a whole number of hours) is reported as a suggested correction. Corrections are stored in the workspace file, applied to effective time, and never written to files. Automatic detection is Phase 4; manual offset entry SHOULD arrive with it.

### 8.10 Computational requirements

Sorting is O(n log n). Step 1 is O(n·k), with k the small number of open sessions (cap 8). Step 2 is O(m) in sessions. Place detection with a spatial grid index is near O(n log n) typically. A 50,000-photo run SHOULD take under 2 seconds on a typical laptop. Distances use the haversine formula (mean Earth radius 6,371 km), which is accurate enough here and needs no library.

### 8.11 Essential versus later

| Essential (MVP) | Later |
|---|---|
| Sessions, activity merge, home, sensitivity, no-GPS handling, confidence | Automatic clock correction, learning from user edits, image-similarity hints, HDBSCAN experiments |

## 9. User Interface and User Experience

### 9.1 Principles

- Suggestions are drafts. Nothing on disk changes during review.
- Show why: every group and warning has a short reason.
- Bulk actions first: the common case is accepting many good groups quickly.
- Fluent Design styling, light and dark themes, per-monitor DPI.

### 9.2 Flow and screens

`Start → Scan → Review → Organize (preview) → Move → Done / History`

| Screen | Contents |
|---|---|
| Start | Choose source, recent folders, include-subfolders toggle |
| Scan | Progress, counts, online-only notice, errors, cancel |
| Review (main) | Cluster list, photo grid, details pane, trays |
| Preview | Destination tree, conflicts, warnings, totals, confirm |
| Progress | Current file, counts, speed, cancel |
| History | Past operations, per-file results, undo |
| Settings | Home places, naming template, exclusions, cache size |

### 9.3 Review screen layout

The screen follows the order of the work: check a group, mark it ready, go to the next, then move.

```
┌ Folder ▾   counts                      Undo Redo History [Preview move of N groups…] ┐
├──────────────────────┬──────────────────────────────────────────────────────────────┤
│ Review progress      │ Group name (editable)                        [Ready & next]  │
│ All · To review ·    │ dates · count · folder it will become     Select all  S M L  │
│ Ready                │ (why it is worth a check, when it is)                        │
│ Fewer ── ○ ── More   │ Day heading  Select all                                      │
│ [cover] name       ✓ │ [▢][▢][▢][▢][▢]                                             │
│ [cover] name       ✓ │ [▢][▢][▢]                                                   │
│ SET ASIDE            │                                                              │
│ Merge N groups       │     [ N selected · Preview · Move to · New group ·           │
│                      │       Split here · Exclude · ✕ ]                             │
└──────────────────────┴──────────────────────────────────────────────────────────────┘
```

- **Top bar:** the opened folder (with *Open another* and *Include subfolders*), counts, **Re-scan** (F5, reads the folder again and keeps saved groups; grouping undo history is reset), undo, redo, history, and one primary action, **Preview move**, which states how many groups are ready.
- **Group list:** progress, filters, the sensitivity control, and one card per group with a one-click ready toggle. Loose, unreviewed, and non-camera photos follow under **Set aside**.
- **Group:** the name is the heading and is edited in place. **Ready & next** (shortcut R) marks the group and opens the next one not yet ready. Thumbnails come in three sizes.
- **Selection bar:** photo actions appear only while photos are selected, and also in the right-click menu.
- **Start screen:** the three steps (open, review, move) and the assurance that nothing moves without confirmation.

The interface follows the Windows light or dark setting.

### 9.4 Cluster cards

Each card MUST show: up to four representative thumbnails (spread across the time range), name, photo count, first and last capture date, place name or "No location", and a confidence indicator using **shape and text** (● High, ◐ Medium, ○ Low) plus a locked icon when user-edited.

A map view is not in the MVP, because online map tiles would disclose photo locations. Place names, distance span, and number of locations cover the geographic display requirement.

### 9.5 Interactions

| Action | Mouse | Keyboard |
|---|---|---|
| Select photos | Click, Shift, Ctrl, rubber band | Arrows, Space, Shift+Arrows |
| Move to cluster | Drag onto card | `M`, then pick |
| Merge | `Ctrl+click` two or more cards → "Merge" in their context menu or below the list | `Ctrl+M` |
| Split here | Context menu → "Start new group here" | `S` |
| New cluster from selection | Context menu | `Ctrl+N` |
| Exclude | Context menu | `X` |
| Rename | Click name | `F2` |
| Full preview | Double-click | `Enter`, `Esc` |
| Undo / redo | Toolbar | `Ctrl+Z` / `Ctrl+Y` |

`Delete` MUST NOT delete files. It is unbound, to avoid confusion.

A **Ready to move** check on each cluster lets users organize a large backlog in batches. Only ready clusters appear in the plan.

### 9.6 Folder naming

Folders are created inside the opened folder by default. The user MAY choose a different **destination folder**:

- The Preview screen shows where the folders will go, with **Change…** and **Use the opened folder**. Changing it rebuilds the plan and moves nothing.
- The folder is picked in the Windows folder dialog. The web view displays the path but never supplies one.
- The choice is remembered for each opened folder. Choosing the opened folder itself restores the default.
- Windows, Program Files, ProgramData, and the app's own data folder are refused.
- If the destination is unavailable (for example, its drive is disconnected) or lacks space, the preview says why, nothing can be confirmed, and the user can choose another.
- The template applies inside the destination, so `{year}` folders are created there. Existing folders are reused and no existing file is overwritten ([section 10.3](#103-duplicate-names-and-collisions)).
- A destination on another drive uses the verified copy in [section 10.4](#104-move-methods).
- Moving photos from inside a synced folder to a destination outside it warns that they leave that service.

**Acceptance**: photos moved to a destination on the same drive and on another drive arrive with identical content; undo returns them; a destination inside a Windows folder is refused; a disconnected destination moves nothing.

The Preview screen offers a **Folder layout** choice. It is remembered for each opened folder, and changing it rebuilds the plan and moves nothing:

| Layout | Example |
|---|---|
| Year, then folder (default) | `2026\2026-12-24 Beach day` |
| Folder only | `2026-12-24 Beach day` |
| Year, month, then folder | `2026\12\2026-12-24 Beach day` |

Year and month are those of the folder's first day. A folder with no reliable date gets neither.

Example, when the user opens `Camera Roll`:

```
Camera Roll\
├── 2025\
│   ├── 2025-06-13_to_06-15 Camping - Lake Arrow\
│   └── 2025-06-21 Springfield\
└── (excluded and unassigned photos stay where they are)
```

PhotoGrouper records the folders it creates and skips them on later scans (FR-SCAN-06), so organized photos are not regrouped. It does not add marker files to the photo folders. If that record is deleted, the user can exclude the folders manually.

The name defaults to the dominant place (from an offline gazetteer such as GeoNames cities data, licensed CC BY, which requires attribution) or "Untitled". Away-from-home multi-day activities default to "Trip to {place}". Folder dates use local capture time and ISO format regardless of UI culture.

A free-form template is not built. If it is added, the tokens would be: `{datePrefix}`, `{year}`, `{month}`, `{startDate}`, `{endDate}`, `{place}`, `{region}`, `{country}`, `{name}`. Each cluster's path MAY later be edited individually, including extra levels.

Names MUST be validated: replace `< > : " / \ | ? *` and control characters, strip trailing dots and spaces, avoid reserved device names (`CON`, `NUL`, `COM1`, …), and check total path length.

#### 9.6.1 Date prefix

A **Prefix folders with date** option puts the capture date at the start of each subfolder name, in `YYYY-MM-DD` form. It is on by default and is set in Settings or on the Preview screen. When off, the folder is named `{name}` only.

**One day:** `2026-12-24 Christmas Eve`

**Multiple days:** when the photos in a folder span more than one date, the user chooses one style. The choices are shown written out with the dates of the photos being moved (from the first folder spanning several days), never with sample dates. When every folder covers one day, no style choice is offered:

| Style | Same year | Across years |
|---|---|---|
| **Short range** (default) | `2026-12-24_to_12-27 Holiday Trip` | `2026-12-30_to_2027-01-02 New Year` |
| Full range | `2026-12-24_to_2026-12-27 Holiday Trip` | `2026-12-30_to_2027-01-02 New Year` |
| Start date only | `2026-12-24 Holiday Trip` | `2026-12-30 New Year` |

Rules:

1. Dates are the local capture dates of the photos that will be in the folder. Excluded photos do not count. The prefix updates when membership changes.
2. **Past midnight:** photos taken before 04:00 count toward the previous day when the folder also has photos from that day, so a party from 21:00 to 01:00 is one day. The cut-off hour is configurable, and 00:00 turns the rule off. It affects folder names only.
3. A range runs from the first to the last date, even if some days between have no photos.
4. Dates that come only from file times (ranks 5 and 6 in [section 7.3](#73-effective-capture-time)) are ignored. If no reliable date remains, the folder gets no prefix and the preview shows a warning.
5. With `{year}` in the template, a folder spanning two years goes under the start year.
6. A folder name edited by hand for one cluster is used as typed; no prefix is added to it.
7. If two clusters would produce the same folder name, the later one gets ` (2)`.

**Acceptance:** each example above is produced from matching test data; photos at 23:00 and 00:30 give a single date; changing the option updates the preview without rescanning.

### 9.7 Acceptance criteria

- A 2,000-photo cluster scrolls smoothly, with placeholders where thumbnails are pending.
- All actions in 9.5 are possible without a mouse.
- Narrator announces cluster name, count, date range, and confidence.
- The sensitivity change preview states how many groups will change before applying.

## 10. File Organization and Movement Workflow

### 10.1 Stages

```
Review → Build plan → Preflight → Preview (dry run) → Confirm → Execute → Verify → Report
```

The **plan** is an immutable list of operations: source path, destination path, expected size and modified time, method, and companion group. The preview shows that exact plan, and execution runs that exact plan. Any change to clusters or settings invalidates it.

### 10.2 Preflight checks

- Source exists and size and modified time match the scanned metadata.
- Destination is writable, with enough free space for copy-based moves.
- Name collisions, both with existing files and within the plan (case-insensitive).
- Path length and invalid names.
- Online-only, locked, or read-only files.
- Source and destination on the same volume or not.
- Whether either side is inside a sync folder, and whether the move crosses that boundary.
- Destination is not a system location or a user-excluded folder.
- A file already at its planned path is left in place.

Blocking problems disable **Confirm** for the affected items only, with a reason.

### 10.3 Duplicate names and collisions

The engine MUST use operations that fail if the target exists; a check followed by an overwriting call is not acceptable.

| Case | Default | User options |
|---|---|---|
| Same name, identical content (SHA-256) at destination | Skip; leave source in place and report | Move with suffix |
| Same name, different content | Rename with suffix `name (2).jpg` | Skip |
| Two planned files with one target | Suffix, ordered by capture time | Edit |

A companion group receives the same suffix on all its files.

### 10.4 Move methods

**Same volume** (the usual case): a rename using `MoveFileExW` **without** `MOVEFILE_REPLACE_EXISTING` or `MOVEFILE_COPY_ALLOWED`. Contents are not rewritten, so embedded metadata and NTFS streams are unaffected.

`std::fs::rename` MUST NOT be used for photo files: on Windows it replaces an existing destination file. A lint (`clippy::disallowed_methods`) SHOULD block it, along with `std::fs::copy`, outside the app-data store.

**Different volume:**

1. Copy to a temporary name in the destination (`<name>.<operation id>.pg-partial`) with `CopyFileExW` and `COPY_FILE_FAIL_IF_EXISTS`.
2. Flush to disk.
3. Verify size and SHA-256 against the source.
4. Restore timestamps and attributes.
5. Rename to the final name without overwrite.
6. Record "verified" in the journal.
7. Delete the source.

The source MUST NOT be deleted unless verification succeeded. If the source then cannot be deleted, the app removes the copy it has just made, so the photo is not left in two places, but only after confirming the source is still there. If the source has vanished, the copy is kept; if neither outcome can be confirmed, the run stops and the move stays open for [section 11.3](#113-interrupted-operations). An online-only source is never copied, even if it became online-only after the preview. Do not use `MOVEFILE_COPY_ALLOWED`, which moves across volumes without verifying. The final rename in step 5 uses the same no-replace call.

### 10.5 Confirmation

The dialog states totals and consequences, for example: "Move 1,240 photos (and 86 companion files) into 18 folders under D:\Pictures. 3 will be renamed. 2 will be skipped." The first time, it also recommends having a backup.

Emptied source folders are left in place by default. Removing them is an opt-in that only removes folders that are completely empty.

### 10.6 Synced folders and cloud placeholder files

The rules apply to any service that keeps a folder in step with a phone or the cloud, not to OneDrive alone. Sync folders are the ones registered with Windows (`StorageProviderSyncRootManager`: OneDrive, Dropbox, Phone Link and others), plus the `OneDrive` environment variable. A service that registers none, for example one that presents a virtual drive, is not recognised, so it gets no warning **[VALIDATE]** per service.

Online-only files (OneDrive Files On-Demand, Dropbox online-only and the like) exist only in the cloud, and reading their content downloads them.

- The scanner MUST detect them by attributes (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`, `FILE_ATTRIBUTE_RECALL_ON_OPEN`, `FILE_ATTRIBUTE_OFFLINE`) **before opening** them.
- The default MUST NOT trigger bulk downloads. Offer:
  1. **Skip content** (default): use file name, folder, and any properties available without download **[VALIDATE]**; mark as limited data.
  2. **Download to analyze**: show estimated size, check free space, throttle, allow cancel. MAY offer to free the space afterwards, restoring the previous state **[VALIDATE]**.
- Thumbnails for online-only files MUST come only from sources that do not hydrate (Shell thumbnail cache or provider thumbnail) **[VALIDATE]**, otherwise show a placeholder.
- Moves **within one sync root** are expected to sync as renames without downloading **[VALIDATE]**.
- Moving an online-only file **out of** the sync root requires downloading it and appears as a deletion in the cloud. This MUST be blocked by default with a clear explanation.
- Moving any synced file out of its sync folder MUST warn that it will be removed from that service and other devices.
- The app SHOULD warn that very large batches take time to sync and MAY cause sync notifications, and SHOULD let the user process in batches.
- If the sync client is not running or is paused, say so in preflight when detectable.

### 10.7 Metadata preservation

The app never opens an image for writing. Same-volume moves preserve everything. Cross-volume copies MUST verify content hash and restore created and modified times. NTFS alternate data streams and permissions SHOULD be preserved by using the Win32 copy functions; warn if the destination file system cannot hold them (for example FAT32 or exFAT).

## 11. Data Integrity and Recovery Mechanisms

### 11.1 Invariants

1. At every instant, each photo exists complete in at least one known location.
2. No existing file is ever overwritten.
3. No file operation happens without a journal entry written durably first.
4. The only deletions are: the source of a verified cross-volume move; the app's own partial files; its own verified copy, when the move is rolled back or the source cannot be removed; opted-in empty folders; and folders the app created that are empty.

### 11.2 Journal

Each move or undo operation has its own append-only JSON Lines file. The first records hold the full plan; each later record is one state change:

```
Planned → Started → [Copied → Verified →] Completed
                 └→ Failed | Skipped
Completed → UndoStarted → Undone
```

A `Started` record MUST be flushed to disk (`File::sync_all`) before the file is touched. Recovery ignores a line cut short by a crash after the plan. A journal with an unreadable line within the plan MUST be refused as damaged. The journal is plain text, so it can be read and acted on without the app.

### 11.3 Interrupted operations

On startup, unfinished operations are reconciled before any new one can begin. Reconciling and undoing MUST NOT start while the opened folder or the destination is unavailable, so that a file on an unplugged drive is not recorded as missing. Setting such an operation aside is still allowed; a later undo settles it.

| Found on disk | Action |
|---|---|
| Source only | Mark not moved |
| Destination only, matches expected | Mark completed |
| Both, hashes equal | Keep both until the user chooses. **Resume** removes the source, **Undo** removes the copy, **Leave as is** keeps both |
| Both, different | Keep both, report |
| Partial file | Remove the app's `.pg-partial` file; source is intact |
| Neither | Report as missing with last known paths; search the destination and source roots by name and size |

The user chooses **Resume**, **Undo**, or **Leave as is**. Nothing resumes automatically.

### 11.4 Undo

Undo is a new journaled operation that reverses completed items. Before moving a file back, it checks that the file is where the journal says, is unchanged (size and modified time, plus hash when recorded), and that the original path is free. Items that fail a check are reported and left alone. A photo and its companions go back together or stay together, although a companion that has since disappeared does not hold the photo back. Undo does not pass through folders that have become links. Cancelling a move or an undo takes effect between photos, never between a photo and its companions. Undo history is retained until the user clears it.

Undo cannot restore changes made by other programs, or by a sync service from another device, after the move. The UI says so.

### 11.5 Other protections

- A named mutex prevents two instances from operating on the same folder.
- A volume disconnect or disk-full error pauses the operation; it does not skip through thousands of failures.
- After a run, verify every destination exists with the expected size.
- The workspace file is replaced atomically and the previous version is kept ([section 13.2](#132-storage)).

### 11.6 Acceptance criteria

- **AC-SAFE-1** Killing the process at any journal state, then relaunching and resuming or undoing, leaves every file present exactly once (or, between copy and source deletion, identical in both places).
- **AC-SAFE-2** With a pre-existing file at a target path, that file's hash is unchanged after execution.
- **AC-SAFE-3** A file modified between preview and execution is skipped and reported.
- **AC-SAFE-4** Move followed by undo restores all paths and content hashes.
- **AC-SAFE-5** Cancelling mid-run leaves a consistent state that can be resumed or undone.
- **AC-SAFE-6** Preview alone creates no folder and changes no file.

## 12. Proposed Technical Architecture

### 12.1 UI framework

| Option | Advantages | Disadvantages |
|---|---|---|
| **Tauri 2 with TypeScript (recommended)** | Mature web libraries for grids and drag and drop; good accessibility foundation; Rust backend | Two languages and toolchains; needs WebView2; data crosses a process boundary |
| Slint | Single Rust toolchain | Own markup language; no ready-made photo grid; newer drag and drop |
| egui / eframe | Pure Rust, quick to build | Immediate-mode tool look; more work for a polished experience |
| iced | Pure Rust, clear state model | Smaller widget set |
| WinUI 3 through `windows-rs` / `windows-reactor` | Native Windows controls | Rust support is in preview |

The requirement for native Windows UI technologies is met only partly: the window, pickers, and thumbnails use Windows, while controls are web content styled to match Fluent Design.

**Frontend stack:** React with TypeScript (strict mode), built with Vite. Fluent UI React for controls, TanStack Virtual for the grid and lists, and `dnd-kit` for drag and drop. All assets MUST be bundled; nothing is loaded from the network.

### 12.2 Layers

```
┌───────────────────────────────────────────────┐
│ ui/                 React + TypeScript        │  WebView2
├──────────── commands, events, thumbnails ─────┤
│ src-tauri/          commands, app state       │  Rust
├───────────────────────────────────────────────┤
│ photogrouper-core   models, clustering,       │
│                     naming, planning          │
├───────────────────────────────────────────────┤
│ photogrouper-infra  metadata, files,          │
│                     JSON store, thumbnails,   │
│                     geocoding                 │
└───────────────────────────────────────────────┘
```

The Rust side is one Cargo workspace. `core` depends on no other crate in it, contains no `unsafe` code, and defines the traits that `infra` implements. `unsafe` Windows calls are confined to small wrappers in `infra`. `core` and `infra` do not depend on Tauri.

| Trait | Responsibility |
|---|---|
| `PhotoScanner` | Enumerate files and attributes |
| `MetadataReader` | Extract raw metadata |
| `CaptureTimeResolver` | Effective time and reliability |
| `ClusteringEngine` | Pure function: photos + settings + locks → clusters |
| `PlaceNameProvider` | Offline reverse geocoding |
| `ThumbnailService` | Generate and cache |
| `MovePlanner` | Clusters → plan with conflicts |
| `FileOperationExecutor` | Execute, verify, undo |
| `FileSystem` | Abstraction for tests and fault injection |
| `WorkspaceStore` | Load and save workspace files and journals |

**Boundary between interface and backend**

- Rust owns the workspace state, including the undo stack. The interface holds only view state such as selection and scroll position, and cannot change files itself.
- Edits are sent as Tauri commands; Rust applies them and returns what changed. Progress is sent as events or channels.
- Commands accept photo, cluster, and operation IDs, not file paths. The folder picker is opened from Rust.
- Thumbnails and previews are served by a custom URI protocol keyed by photo ID, not sent as encoded strings in command results.
- Large lists are fetched in pages or compact summaries; full metadata is requested only for what is shown.
- TypeScript types for commands SHOULD be generated from the Rust types (for example with `ts-rs` or `tauri-specta`) so the two cannot drift.
- Tauri's native file-drop handling MUST be turned off (`dragDropEnabled: false`), or in-page drag and drop does not work on Windows.

### 12.3 Crates

| Need | Recommendation |
|---|---|
| Application shell | `tauri` 2, `tauri-plugin-dialog` |
| Windows APIs | `windows` (file moves, attributes, mutex) |
| Metadata | `nom-exif` |
| Dates and time zones | `jiff`, with its bundled time zone data |
| Time zone from coordinates | `tzf-rs` (offline) |
| Persistence | `serde`, `serde_json` |
| Directory scanning | `walkdir` |
| Parallelism and channels | `rayon`, `crossbeam-channel` |
| Hashing | `sha2` |
| Errors and logging | `thiserror`, `anyhow` (app only), `tracing` |
| Thumbnails | Windows Shell (`IShellItemImageFactory`), fallback to WIC |
| Distance, clustering, place lookup | In-house; small and testable |
| Testing | `cargo test`, `proptest`, `criterion`, `cargo-fuzz`; Vitest for the interface |

Verify each crate's current version, maintenance state, and licence before adoption; `cargo-deny` SHOULD check licences and advisories in CI. Audit npm dependencies as well. Commit `Cargo.lock` and the npm lock file.

HEIC decoding depends on the Windows HEIF and HEVC codec extensions, which may not be installed **[VALIDATE]**. Metadata reading does not depend on them. Detect missing codecs and explain how to add them.

### 12.4 Background processing

- Pipeline with bounded channels: enumerate → read metadata → collect in memory, with limited parallelism (start at 4; lower for network or spinning disks).
- Thumbnails are generated on demand, visible items first, and cancelled when scrolled away.
- Work runs on dedicated threads and a `rayon` pool; no async runtime is needed. Commands return quickly; long work reports to the interface through Tauri events or channels.
- Every long operation checks a shared cancellation flag and reports throttled progress (about 10 updates per second).
- A panic while processing one file is caught, recorded as that file's error, and does not end the run. Release builds therefore keep `panic = "unwind"`.
- File execution is **sequential** for predictability and a simple journal.

### 12.5 Thumbnail cache

Stored in `%LOCALAPPDATA%\PhotoGrouper\thumbs`, keyed by a hash of file identity, size, and modified time. A file keeps its entry after a move. Default limit 2 GB, least-recently-used eviction, clearable in Settings. EXIF orientation MUST be applied.

#### 12.5.1 Full-size previews

The web view cannot reliably display HEIC or TIFF, so the backend converts them for the full-size view. Thumbnails come from the Windows services described above.

| Format | Full-size preview |
|---|---|
| JPEG, PNG | Original file, served read-only |
| HEIC / HEIF | Decoded with WIC and converted to JPEG |
| TIFF | Decoded with WIC and converted to JPEG; first page only |
| Video | Original file, served read-only in ranges and played in the view ([section 7.6](#76-videos)) |

Conversion rules:

- It happens on demand, off the UI thread, and is cancelled if the user moves on.
- The result has EXIF orientation applied, exactly once, and colours converted to sRGB.
- It is scaled down to fit the display (long edge at most 4096 px).
- It is held in a small in-memory cache. The next and previous photos MAY be converted ahead.
- The original is opened read-only and never changed. No converted file is written to the photo folders.
- If the HEIC codecs are missing or decoding fails, show the thumbnail if there is one, or a placeholder, with the reason.
- An online-only file is not downloaded for a preview without the user's consent.

**Acceptance:** HEIC and TIFF samples, including rotated ones, display upright in the full-size view; source file hashes and timestamps are unchanged; with codecs absent, the app explains the problem and keeps working.

### 12.6 Packaging

Recommendation: the Tauri bundler's per-user NSIS installer (no administrator rights). The program installs to `%LOCALAPPDATA%\Programs\PhotoGrouper`. App data stays in `%LOCALAPPDATA%\PhotoGrouper`, apart from the program, and uninstalling SHOULD leave it in place so undo history survives. WebView2 ships with Windows 11; for Windows 10 the installer MUST check for it and offer to install it. The executable manifest MUST declare long-path and per-monitor DPI awareness. Code signing is needed for distribution beyond the developer's machine.

## 13. Data Models and Application State

### 13.1 Entities

```rust
struct PhotoItem {
    id: PhotoId,
    relative_path: PathBuf,
    size_bytes: u64,
    created: Timestamp,
    modified: Timestamp,
    identity: Option<FileIdentity>,      // volume + NTFS file ID
    cloud_state: CloudState,             // Local, OnlineOnly, Pinned
    kind: SourceKind,                    // Camera, Screenshot, Received, Unknown
    time: CaptureTime,
    location: Option<Location>,          // point + source (Exif, Inferred, Manual)
    device: Option<DeviceKey>,
    dimensions: Option<(u32, u32)>,
    companion_group: Option<GroupId>,
    status: ScanStatus,
    content_hash: Option<[u8; 32]>,
}

struct CaptureTime {
    local: Option<DateTime>,             // wall-clock time
    utc: Option<Timestamp>,
    source: TimeSource,
    reliability: Reliability,
    offset_assumed: bool,
}

struct Cluster {
    id: ClusterId,
    name: Option<String>,
    folder_override: Option<PathBuf>,
    kind: ClusterKind,                   // Suggested, Manual, NeedsReview, Loose, NotCamera
    locked: bool,
    ready: bool,
    confidence: Confidence,
    reasons: Vec<ConfidenceReason>,
}

struct Membership { photo: PhotoId, cluster: ClusterId, assigned_by_user: bool }
struct DeviceCorrection { device: DeviceKey, offset_seconds: i64, range: Option<DateRange> }
struct HomePlace { center: GeoPoint, radius_km: f64, range: Option<DateRange> }
// Workspace also holds: excluded photo IDs and created folders.

struct MoveOperation {
    id: OperationId,
    kind: OperationKind,
    created: Timestamp,
    status: OperationStatus,
    destination_root: PathBuf,
}

struct MoveItem {
    sequence: u32,
    photo: PhotoId,
    source: PathBuf,
    destination: PathBuf,
    expected_size: u64,
    expected_modified: Timestamp,
    method: MoveMethod,
    state: ItemState,
    hash: Option<[u8; 32]>,
    error: Option<String>,
}
```

### 13.2 Storage

There is no database. All records are held in memory while the app runs, and saved as JSON so that work survives closing the app or a crash. A **workspace** is one opened folder, stored in `%LOCALAPPDATA%\PhotoGrouper\workspaces\<hash of folder path>\`:

| File | Contents | Written |
|---|---|---|
| `metadata.json` | Metadata read from each photo, so unchanged files are not read again. Disposable: it can be rebuilt by rescanning | After a scan |
| `workspace.json` | User work and settings: clusters, memberships, names, exclusions, corrections, home places, created folders | Autosaved, within 2 seconds of a change |
| `operations\<id>.jsonl` | Move and undo journals ([section 11.2](#112-journal)) | During execution |

Rules:

- Each JSON file carries a format version.
- Save by writing a temporary file, flushing it, then replacing the original, keeping one `.bak` copy.
- Photos are matched across runs by relative path, size, and modified time.
- App data MUST NOT be stored in the photo folder or any other synced folder.

A database MAY be reconsidered if searching across folders is added or if saving becomes too slow. `WorkspaceStore` isolates that choice.

### 13.3 Workspace state

```
New → Scanning → Reviewing ⇄ Planning → Executing → Reviewing
                                 ↘ (crash) → RecoveryRequired
```

Editing is disabled while executing.

### 13.4 Edits and reclustering

Edits are commands with inverses, kept in memory for undo and redo during the current run. The results are saved; the undo stack is not. Any membership edit, rename, or manual creation locks the cluster. Reclustering runs only on photos that are not in locked clusters and not excluded. New photos found by rescan that would fit a locked cluster are shown as a suggestion, not added silently.

## 14. Error Handling and Edge Cases

### 14.1 Principles

Errors are per item where possible. Messages say what happened, what was not changed, and what to do. Details go to the log. No raw stack traces in the UI.

### 14.2 Edge cases

| Situation | Expected behaviour |
|---|---|
| No GPS | Time-based grouping, optional inferred location, confidence reduced |
| Missing or unreliable timestamp | Lower-ranked source; if only file times, place in Needs review |
| Camera clock wrong | Flag conflicts; suggest or accept a correction; never edit files |
| Time zone change while travelling | Order by UTC, display local; travel does not split an activity |
| Daylight saving transition | Order by UTC; flag ambiguous local times without offset |
| Several cameras or phones | Grouped by time and place, not by device |
| Screenshots and downloads | Screenshots and Not-from-camera trays, excluded by default |
| Several activities in one day | Split by gap and distance; folder names get distinct place or `(2)` |
| Multi-day, multi-place trip | Home-aware merge into one activity; user can split by day |
| Repeated visits to a place | Separate activities |
| Tens of thousands of images | Virtualized UI, streaming scan, batch by "Ready" |
| Exact duplicates | **Find duplicates** compares the content of same-size files (online-only files are not read). Nothing is deleted unless the user ticks copies and confirms the usual delete preview, and at least one copy of each set must stay |
| Near-duplicates and bursts | Kept together by time; visual similarity is a future feature |
| Already organized subfolders | Show current folder; option to treat each existing folder as a locked cluster or to skip |
| Online-only files | See 10.6 |
| File open in another program | Skip, report, offer retry |
| Permission denied | Skip, report; never request elevation automatically |
| Corrupted or truncated file | Index with available data; flag; movable only if the user includes it |
| Extension does not match content | Detect by content; keep the original extension |
| Path too long | Enable long-path support; block items that still fail and suggest shorter names |
| Network or removable drive | Allowed with a warning; treat as cross-volume where appropriate |
| Files added or changed during review | Preflight detects; offer rescan |
| Empty source or no supported files | Explain what was found |

## 15. Performance and Scalability Considerations

Targets on a 4-core laptop with SSD and local files (**[VALIDATE]** in Phase 1):

| Operation | 10,000 photos | 50,000 photos |
|---|---|---|
| First scan and metadata | ≤ 2 min | ≤ 10 min |
| Rescan, no changes | ≤ 15 s | ≤ 60 s |
| Clustering | < 0.5 s | < 2 s |
| Reopen a previously scanned folder | < 3 s | < 8 s |
| Peak memory, including WebView2 processes | < 600 MB | < 1.2 GB |
| Same-volume move | ≤ 2 min | ≤ 10 min |

Online-only files, network drives, and cross-volume moves are limited by transfer speed and are excluded from these targets.

Design rules: virtualize all lists and grids; never hold full-size images in memory except the one previewed; serialize saves off the UI thread; hash only when needed (cross-volume moves and duplicate candidates); show first results while the scan continues, but allow edits only after clustering completes.

## 16. Security and Privacy Considerations

- Photos, locations, and home places are sensitive. All processing is local.
- No telemetry, analytics, or automatic crash upload. Any future opt-in MUST be off by default and exclude paths, coordinates, and images.
- No network access in the MVP. Place names come from bundled data.
- Logs MUST NOT contain coordinates or image data. Paths appear in local logs; warn before the user shares a log, and offer redaction.
- Treat image files and metadata as untrusted input: memory-safe parsers where possible, size and depth limits, timeouts, fuzzing, and current dependencies. Codec vulnerabilities are mitigated by keeping Windows updated.
- Never use metadata values directly in paths; sanitize names and reject `..` and absolute segments in templates.
- Run as the standard user.
- Lock down the web view: a strict Content Security Policy, no remote content or navigation, the minimum Tauri capabilities, and no file system or shell plugins exposed to the interface.
- File names and metadata are untrusted text: render them as text only, never as HTML.
- Confirm whether WebView2 sends any diagnostics of its own, and configure it to meet NFR-07 **[VALIDATE]**.
- App data is protected by the user profile's permissions. Provide **Delete app data** for a folder, which removes its metadata cache, review work, thumbnails, and history after warning that undo and the record of created folders will be lost.
- The app does not strip GPS from files; users who share folders should know metadata is preserved.

## 17. Testing and Validation Strategy

### 17.1 Levels

| Level | Focus |
|---|---|
| Unit | Time resolution, distance, clustering rules, naming, sanitizing, planning |
| Property-based | Clustering determinism; each photo in exactly one place; plans never overwrite |
| Integration | Real files on NTFS, workspace save and load, move and undo, cross-volume with a virtual disk |
| Fault injection | Fail or kill at each journal state; disk full; access denied; volume removed |
| UI | Component tests with Vitest and React Testing Library; core flows end to end with Windows UI Automation |
| Manual | OneDrive scenarios on a test account, accessibility, real libraries |

Tests MUST NOT run against a personal photo library. Destructive tests use generated copies.

### 17.2 Fixtures

A generator that creates small synthetic images with chosen EXIF values, plus real samples from several phones and cameras (with consent and location data suitable to store) for format compatibility.

### 17.3 Clustering validation

Required scenarios:

| # | Scenario | Expected at default sensitivity |
|---|---|---|
| 1 | Camping, 3 days, 1 km area, away from home | One activity |
| 2 | 10-day vacation, 4 cities | One activity |
| 3 | Morning game and evening dinner 40 km apart | Two |
| 4 | Same park on two weekends | Two |
| 5 | Two evenings at home on consecutive days | Two |
| 6 | Two phones at distant places at the same time | Two, not interleaved |
| 7 | All-day hike with 20-minute gaps over 15 km | One |
| 8 | Camera without GPS during a phone-documented event | Joined to it |
| 9 | Long-haul flight across time zones during a trip | One, correct order |
| 10 | Library with no GPS | Sensible time groups, confidence at most Medium |

Metrics against hand-labelled libraries: pairwise precision, recall, and F1; number of user corrections (merges, splits, moves) per 1,000 photos. Always compare with the fixed-gap baseline; if the recommended algorithm does not beat it clearly, simplify.

### 17.4 Release gate

All AC-SAFE criteria pass, all 17.3 scenarios pass, and no known data-loss defect is open.

## 18. Recommended Development Phases

| Phase | Scope | Exit criteria |
|---|---|---|
| **0 Spikes** | Grid and multi-select drag and drop in Tauri at 10,000 items with thumbnail delivery and screen reader check; metadata crate coverage; OneDrive placeholder behaviour; HEIC thumbnails | Each related **[VALIDATE]** item resolved and recorded |
| **1 Core engine** | Solution skeleton, scanner, metadata, time resolution, JSON storage, clustering with confidence, a read-only command-line report | All 17.3 scenarios pass; tuned on at least two real libraries; performance measured |
| **2 Review UI** | Cluster list, grid, preview, place names, all edits, undo, autosave, sensitivity, confidence | FR-ORG (MVP items) accepted; usability test with 2–3 people |
| **3 Safe organize** | Naming, plan, preflight, preview, execute, journal, recovery, undo | All AC-SAFE pass, fault injection included |
| **4 Refinement** | Clock correction, RAW, copy mode, CSV export, location assignment, polish, signed installer | Public-ready |

### 18.1 MVP definition

Phases 0–3: JPEG, HEIC, PNG, TIFF; local and hydrated OneDrive files; online-only files skipped or downloaded by choice; sessions and activities with sensitivity and confidence; full review editing; offline place names; dry run, safe move, recovery, undo; companion files; videos.

Deliberately excluded: maps, RAW, image recognition, automatic clock correction, copy mode, multiple destination rules.

Ordering note: clustering comes before UI so quality can be judged on real data early. Move code is not enabled in any build before Phase 3 passes its safety tests.

### 18.2 Implementation plan

Tasks are listed in build order within each phase. A task starts when the tasks under **Needs** are done. Size is relative effort (S, M, L), not a duration.

#### Working rules

- Work in small branches, one task or less per pull request.
- Each task includes its tests. It is done when its **Done when** condition holds and CI passes.
- Develop and test against generated or copied photos only, never a personal library.
- Record the outcome of every spike and every changed decision in [section 20](#20-open-questions-and-architectural-decisions).
- If a result contradicts this document, update the document before writing more code on the old assumption.

#### Repository layout

```
PhotoGrouper/
├── Cargo.toml              Rust workspace
├── crates/
│   ├── photogrouper-core/
│   ├── photogrouper-infra/
│   └── photogrouper-cli/   Phase 1 report tool
├── src-tauri/              Tauri commands and app state
├── ui/                     React + TypeScript
├── fixtures/               photo generator and labelled scenarios
├── spikes/                 throwaway prototypes
└── docs/
```

#### Phase 0: Spikes

| ID | Task | Needs | Size | Done when |
|---|---|---|---|---|
| P0-1 | Workspace, Tauri shell, and CI (`cargo fmt`, `clippy`, `cargo test`, `cargo-deny`, TypeScript check, Vitest) | — | S | An empty app builds and CI passes on Windows |
| P0-2 | Metadata spike on real files from several devices | P0-1 | S | Every field in 7.2 is confirmed, or a fallback is chosen |
| P0-3 | Grid spike: 10,000 thumbnails, multi-select, drag and drop, screen reader, memory | P0-1 | M | Frontend choice confirmed or changed |
| P0-4 | OneDrive spike with a test account: hydration, thumbnails, moves (V1–V5) | P0-1 | M | Behaviour recorded; section 10.6 updated |
| P0-5 | HEIC thumbnail and missing-codec spike; WebView2 diagnostics check | P0-1 | S | Results recorded |

#### Phase 1: Core engine

| ID | Task | Needs | Size | Done when |
|---|---|---|---|---|
| P1-1 | Core data models and traits | P0-2 | S | Models in section 13 compile with serialization tests |
| P1-2 | Fixture generator and the labelled scenarios in 17.3 | P1-1 | M | Scenarios are reproducible from code |
| P1-3 | Scanner: traversal, exclusions, placeholder detection | P1-1, P0-4 | M | FR-SCAN acceptance passes; no placeholder is hydrated |
| P1-4 | Metadata reader, source classification, companion pairing | P1-3 | M | Every fixture file is accounted for |
| P1-5 | Capture time resolution | P1-4 | M | Each rank in 7.3 has tests |
| P1-6 | Place detection and home proposal | P1-5 | S | Home found in fixtures |
| P1-7 | Session and activity clustering, with confidence | P1-2, P1-6 | L | All 17.3 scenarios pass; output is deterministic |
| P1-8 | Workspace store | P1-1 | S | Save, reload, and interrupted-save tests pass |
| P1-9 | Command-line report | P1-7, P1-8 | S | Prints groups and reasons for a folder |
| P1-10 | Tune on two real libraries (copies) and benchmark | P1-9 | M | Compared with the fixed-gap baseline; targets in section 15 checked |

**Checkpoint:** if suggestions are not clearly better than the baseline, fix or simplify clustering before starting the interface.

#### Phase 2: Review interface

| ID | Task | Needs | Size | Done when |
|---|---|---|---|---|
| P2-1 | Tauri commands, events, and generated TypeScript types | Phase 1 | M | Interface can scan and list groups |
| P2-2 | Thumbnail service, cache, and URI protocol | P0-3, P2-1 | M | Visible items load first; cache limit holds |
| P2-3 | Start and Scan screens, home confirmation, online-only choice | P2-1 | M | Steps 1–3 of workflow W1 work |
| P2-4 | Offline place names | P2-1 | S | Works with networking disabled |
| P2-5 | Cluster list, photo grid, details pane, full preview with HEIC and TIFF conversion | P2-2, P2-4, P0-5 | L | FR-ORG-01 and 02 and the acceptance in 12.5.1 pass |
| P2-6 | Edit commands with undo, redo, and autosave | P2-1 | M | Edits survive a forced close |
| P2-7 | Rename, merge, split, drag and drop, exclude, trays | P2-5, P2-6 | L | FR-ORG-03 to 10 accepted |
| P2-8 | Sensitivity, locking, confidence display, incremental rescan | P2-7 | M | Locked groups never change on recompute |
| P2-9 | Keyboard and screen reader pass; usability test with 2–3 people | P2-8 | M | Findings fixed or logged |

#### Phase 3: Safe organize

| ID | Task | Needs | Size | Done when |
|---|---|---|---|---|
| P3-1 | Folder naming, date prefix, sanitizing | Phase 2 | M | Acceptance in 9.6.1 passes |
| P3-2 | File system trait with fault injection | Phase 2 | M | Any operation can be made to fail in tests |
| P3-3 | Move planner and preflight | P3-1, P3-2 | M | Property tests show no plan overwrites a file |
| P3-4 | Journal and same-volume executor | P3-3 | L | AC-SAFE-2, 3, and 5 pass |
| P3-5 | Cross-volume copy, verify, delete | P3-4 | M | Tests on a virtual disk pass |
| P3-6 | Recovery at startup | P3-4, P3-5 | L | AC-SAFE-1 passes at every journal state |
| P3-7 | Undo and History screen | P3-6 | M | AC-SAFE-4 passes |
| P3-8 | Preview, confirmation, and progress screens | P3-3, P3-4 | M | AC-SAFE-6 passes |
| P3-9 | Manual OneDrive test run and release gate | P3-7, P3-8 | M | Section 17.4 satisfied |

Moving files MUST stay disabled in builds given to anyone until P3-9 is complete. This is the MVP.

#### Phase 4: Refinement

Independent tasks, to be ordered by user feedback: clock correction, RAW, copy mode, CSV export, manual location, About and licence notices, signed installer.

### 18.3 Implementation status

As of 2026-12-24.

| Task | State | Notes |
|---|---|---|
| P0-1 | Partly | Workspace, Tauri shell, CI. No `cargo-deny`; CI has not run |
| P0-2, P0-4, P0-5 | Not started | Need real photos and a OneDrive test account |
| P0-3 | Not started | Grid and drag and drop are built, but not tested at 10,000 photos or with a screen reader |
| P1-1 | Partly | Models cover what is used; traits are not yet defined |
| P1-2, P1-5 to P1-7 | Done | Verified on synthetic data only |
| P1-3, P1-4 | Partly | Online-only and junction handling untested; XMP dates not read; mismatched RAW and JPEG times not flagged |
| P1-8, P1-9 | Done | Workspace stores edited groups, exclusions, sensitivity, and home |
| P1-10 | Partly | 20,027 generated JPEGs: scan 30 s, grouping 0.02 s. No real libraries or baseline comparison |
| P2-1 | Done | TypeScript types are written by hand, not generated |
| P2-2 | Partly | Shell thumbnails, cache pruned at startup. Visible-first ordering relies on lazy loading |
| P2-3 | Partly | Online-only files are skipped; there is no download option |
| P2-4 | Done | GeoNames places over 1,000 people, chosen by distance allowing for size; works offline. Attribution is on the review screen. Multi-day groups away from home are named "Trip to …". No region or country |
| P2-5 | Partly | HEIC and TIFF previews use the Shell thumbnail service, not WIC as in 12.5.1; untested |
| P2-6, P2-7 | Done | Checked in the running app: rename, merge, split, drag, exclude, undo, redo, reload. New group and Move to were not exercised in the app |
| P2-8 | Partly | No incremental rescan; sensitivity does not preview how many groups change |
| P2-9 | Not started | Keyboard shortcuts exist; no screen reader pass or usability test |
| P3-1 | Partly | Default template, date prefix, sanitizing, and a chosen destination folder. No other tokens or custom paths for one group. Day cut-off has no setting in the interface |
| P3-2 | Done | `FileSystem` trait; tests inject a crash before and after each move |
| P3-3 | Partly | Planner and preflight with targeted tests, not property tests. Free space is checked for another drive; the sync warning covers folders registered with Windows. No path-length check |
| P3-4 | Done | AC-SAFE-2, 3, and 5 covered by tests |
| P3-5 | Done | Tests simulate a second drive and interrupt each step; one real move between two local drives and back. Network, FAT32, and exFAT drives untested |
| P3-6 | Partly | Recovery is offered when the folder is opened, not at app start. Crashes are simulated at each move, not by killing the process at every journal write |
| P3-7 | Done | Undo is appended to the move's own journal rather than written to a new one |
| P3-8 | Partly | Preview, confirmation, progress, and result. The first-time backup advice is shown every time |
| P3-9 | Not started | Needs a manual OneDrive run. Online-only files are never moved |

Deleting (section 5.5) is built. It was tested on generated files on a local NTFS drive, and the refusal on a network share path. Synced folders, removable drives, and a disabled Recycle Bin are untested.

Video support (section 7.6) is built. It was tested with generated H.264 files laid out as Android and iPhone clips, including grouping, playback, move, and undo. Recordings from real phones, HEVC playback, and **Open in player** are untested.

A second launch brings the running window forward. Also outstanding: list payloads are not paged (section 12.2).

Moving is enabled in local development builds. Such a build MUST NOT be given to anyone until P3-9 is complete.

The checkpoint after Phase 1 is **not yet passed**; Phase 2 was started ahead of it.

## 19. Future Enhancements

- Optional map view with explicit consent for online tiles, or offline tiles.
- Video trimming, frame grabs, and matching a video to a nearby photo's location when it has none.
- Near-duplicate and best-shot detection.
- Local image recognition for suggested names (scenes, events).
- Optional on-device face grouping, with separate consent.
- Calendar file import to name events.
- Learning sensitivity from the user's edits.
- Import of new photos into existing activity folders.
- Named places ("Grandma's house").
- Optional writing of names to XMP sidecars.
- Additional languages.

## 20. Open Questions and Architectural Decisions

### 20.1 Decisions proposed

| ID | Decision | Rationale | Trade-off |
|---|---|---|---|
| AD-1 | Tauri 2: Rust backend, TypeScript and React interface | Mature interface libraries; safety-critical logic stays in Rust | Two toolchains; WebView2 dependency; data crosses a process boundary |
| AD-2 | Custom two-level clustering | Explainable, fast, handles trips and repeat visits | Needs tuning; we own the code |
| AD-3 | Move, not catalogue-only | The stated goal is real folders | Requires a serious safety engine |
| AD-4 | JSON files outside synced folders, no database | The app is a session tool over one folder; simple and readable | Whole file rewritten on save; no cross-folder search; not shared across PCs |
| AD-5 | No image writes | Protects originals | Corrections and names are not portable |
| AD-6 | No network in MVP | Privacy, simplicity | Coarser place names, no map |
| AD-7 | Never overwrite, or delete a duplicate without the user choosing it | Safety | Users choose which copies go |
| AD-8 | Sequential file execution | Simple recovery | Slower cross-volume moves |
| AD-9 | Create subfolders inside the opened folder | Matches how the user wants to work; stays on one volume and sync root | Later scans must skip created folders |

### 20.2 Assumptions requiring validation

| # | Assumption | How to test |
|---|---|---|
| V1 | Some metadata of online-only files is readable without download | Spike with a OneDrive test folder; monitor hydration |
| V2 | Thumbnails for online-only files can be obtained without download | Same |
| V3 | Moves within a sync root sync as renames without download or re-upload | Same, observing the web client |
| V4 | The OneDrive mobile app does not re-upload photos after they are moved | Test on iOS and Android |
| V5 | Freeing space restores a file's previous cloud state | Spike |
| V6 | HEIC thumbnails work with installed codecs, and detection of missing codecs is reliable | Clean virtual machine |
| V7 | The web view meets the grid, drag-and-drop, memory, and accessibility needs, and the metadata crate returns all required fields | Spikes on real files and a 10,000-item grid |
| V8 | Default clustering parameters suit typical family libraries | Labelled libraries |
| V9 | Performance targets are achievable | Benchmarks |
| V10 | Users are content without a map in the first release | Usability test |

### 20.3 Questions for the product owner

Each has a working default so development can proceed.

| # | Question | Working default |
|---|---|---|
| Q1 | Is this for personal use or public distribution? (Affects signing, localization, support) | Personal first, built so it can be distributed |
| Q2 | Should videos be grouped with photos? Phone uploads often mix them | **Decided:** yes |
| Q3 | Preferred folder structure? | `{year}\{date} {name}` |
| Q4 | Where do the new folders go? | **Decided:** subfolders inside the opened folder; another root is optional |
| Q5 | How much of the library is online-only, and is bulk download acceptable? | Skip unless the user opts in |
| Q6 | Is Windows 10 support required? | Best effort only |
| Q7 | Are Spanish or other UI languages needed at launch? | English, localization-ready |
| Q8 | Should screenshots get their own destination folder? | Leave in place |
