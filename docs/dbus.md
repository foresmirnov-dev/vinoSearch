---
title: D-Bus interface
nav_order: 8
---

# D-Bus interface

The runner owns `dev.vinosearch.Runner` on the session bus. It starts at login via XDG autostart or on demand via D-Bus activation (`vinosearch krunner --install` writes both). Models load lazily on the first query or indexing job.

Bus names and `Status` keys are defined as constants in `vinosearch_shared::dbus`.

| Object | Interface | Purpose |
|---|---|---|
| `/runner` | `org.kde.krunner1` | KRunner (`Match`, `Actions`, `Run`, `Teardown`) and `vinosearch menu` (`Match`) |
| `/gnome` | `org.gnome.Shell.SearchProvider2` | GNOME Shell overview search |
| `/control` | `dev.vinosearch.Control1` | Settings window and CLI control |

## `org.kde.krunner1`

| Method | Description |
|---|---|
| `Actions() → a(sss)` | Returns match actions, among them `open-folder`, `find-similar` and `show-all`. |
| `Match(s query)` | Searches the index (`code:` queries search source code only, and [filters](using.md#filters) apply here and in every search below). Each match includes `subtext`, `urls`, `category`, `actions` (including `open-summary` / `open-transcript` on vinoWhisper sessions), and `line` (`u`) or `page` (`u`) for `vinosearch menu`. |
| `Run(s matchId, s actionId)` | Rejects non-indexed IDs. Default action opens the file at the match (or plays the indexed recording for a session transcript, while `open-transcript` opens the text). `open-folder` opens the parent directory; `find-similar` opens `vinosearch-settings --similar` with the file, and isn't offered for audio and video. `show-all` opens `vinosearch-settings --search`. |

### Opening at the match

- Text files open at the matching line in `editor` or the default app (VS Code, Kate, KWrite, GNOME Text Editor, gedit, Zed, JetBrains IDEs).
- PDFs open at the matching page in Okular, Evince, Papers, or Zathura.
- Audio and video play from the matching second in `player` or mpv (`--start=`), VLC (`--start-time=`), or Celluloid (`--mpv-start=`). Haruna, Totem, and Showtime lack a start-time CLI flag and open at the start.
- vinoWhisper sessions play their indexed recording (matched by attestation SHA-256) from the matched `[MM:SS]`.
- Other files open via `xdg-open`. Match positions are cached from the most recent search.

## `org.gnome.Shell.SearchProvider2`

Runs the same search logic as KRunner's `Match`, returning top text hits followed by image hits (or code hits only for `code:` queries). Result IDs are file paths.

| Method | Description |
|---|---|
| `GetInitialResultSet(as terms)` | Joins `terms` and searches (returns empty for fewer than 3 characters besides filters). |
| `GetSubsearchResultSet(as previous, as terms)` | Runs a fresh semantic search. |
| `GetResultMetas(as ids)` | Returns `id`, `name`, `description` (directory, location, and snippet), and `gicon`. |
| `ActivateResult(s id, as terms, u timestamp)` | Opens the file at the match. |
| `LaunchSearch(as terms, u timestamp)` | Opens `vinosearch-settings --search` with the query. |

Because GNOME Shell ignores `~/.local/share` for search providers, `vinosearch integrate gnome` writes the provider under `~/.local/share/vinosearch/xdg/gnome-shell/search-providers/`, adds it to `XDG_DATA_DIRS` in `~/.config/environment.d/60-vinosearch.conf`, and creates `~/.local/share/applications/dev.vinosearch.desktop` (required by GNOME Shell). Changes apply on the next login. `vinosearch integrate gnome --off` removes the provider and `environment.d` file.

## `dev.vinosearch.Control1`

`Status` reads shared worker state, `RecentFiles`, `Names`, `Filters`, `OnlyKind` and the past-search methods use SQLite directly, and mutating methods enqueue work. `Search` waits for the worker if indexing or loading models. `FileText` and `Similar` run on a thread of their own. Errors return `org.freedesktop.DBus.Error.Failed`.

| Method | Signature | Description |
|---|---|---|
| `Status` | `() → a{sv}` | Returns current service state (keys below). |
| `Reindex` | `(s path) → ()` | Queues a directory for indexing and starts watching it. Fails if missing, not a directory, or excluded. |
| `Forget` | `(s path) → ()` | Stops watching a root and deletes its index entries. |
| `CheckNow` | `() → ()` | Reconciles every root by mtime and size after active indexing finishes. |
| `PauseIndexing` | `() → ()` | Pauses indexing after the current chunk until `ResumeIndexing` (does not persist across restarts). Searches still work. |
| `ResumeIndexing` | `() → ()` | Resumes paused indexing, skipping unchanged files. |
| `Prepare` | `() → ()` | Loads the search model ahead of a search. If no search follows, it unloads after a minute, or `idle_unload_minutes` if shorter. |
| `Unload` | `() → ()` | Unloads loaded models from memory immediately. |
| `FetchModel` | `() → ()` | Downloads missing or corrupt SHA-256-verified models in the background. Fails if already downloading. |
| `DeleteModel` | `() → ()` | Unloads and deletes all downloaded models. Fails if a download is running. |
| `ClearCache` | `() → ()` | Deletes OpenVINO's compiled-model cache. |
| `Quit` | `() → ()` | Releases the bus name and exits cleanly. |
| `ApplyEncryption` | `() → ()` | Reloads `[encryption]` from `config.toml`, applies encryption changes immediately, or re-prompts a locked keyring (`seal_waiting`). |
| `Rekey` | `() → ()` | Seals a new key and re-encrypts the index. Fails if not encrypted. |
| `LargestFolders` | `(u limit) → a(st)` | Returns up to `limit` non-overlapping subfolders with the most chunks as `(path, chunks)`. |
| `RecentFiles` | `(u limit) → a(ssx)` | Returns up to `limit` (max 50) recent text files and documents as `(path, kind, mtime_unix)`. |
| `Search` | `(s query, u limit) → a(ssdssux)` | Full search (max 100 per kind) returning `(path, kind, score, snippet, unit, at, mtime_unix)`. `kind` is `text`, `document`, `session`, `media`, `image`, or `code`. |
| `Names` | `(s query, u limit) → a(ssdssux)` | Files whose contents aren't indexed whose name has every word of `query`, best first (max 100), as `Search` returns them with `kind` `name` and `score` 0. Empty while `[formats.names]` is off, for fewer than 3 characters, for `code:` queries, and for filters only an indexed file can meet: camera, resolution, length and date taken. Newest first for filters alone. Needs no model. |
| `Similar` | `(s path, u limit) → a(ssdssux)` | The indexed files most like the indexed one at `path`, best first (max 100), as `Search` returns them. Nothing is left out for a low score. Needs no model. Fails if `path` has nothing in the index to compare; audio and video never do. |
| `Filters` | `(s query) → a(ss)` | The words of `query` that are read as [filters](using.md#filters), in order, as `(filter, query_without_it)`. The second is empty when nothing is left. |
| `OnlyKind` | `(s query) → s` | The one kind of file `query` can find, named as in `Search`: `media` for "videos over 1 gb". Empty if it can find several. Doesn't say whether that kind is turned on. |
| `Searches` | `() → a(ssb)` | The search window's past searches as `(query, filters, saved)`: saved ones, then up to 50 recent ones, each newest first. `filters` is text the window wrote, empty for none. |
| `RememberSearch` | `(s query, s filters) → ()` | Adds a recent search, or moves it to the top. Leaves a saved one as it is, and does nothing while `remember_searches` is off. |
| `SaveSearch` | `(s query, s filters) → ()` | Saves a search, with these filters if it was saved already. |
| `UnsaveSearch` | `(s query) → ()` | Makes a saved search a recent one again. |
| `ForgetSearch` | `(s query) → ()` | Removes a search, saved or not. |
| `Open` | `(s path, u at) → ()` | Opens an indexed file, or one `Names` finds, at position `at` (`0` for start; seconds for media). Fails for any other. |
| `Play` | `(s path, u second) → ()` | Plays an indexed media file or a session's indexed recording from `second`. |
| `OpenFolder` | `(s path) → ()` | Opens the parent directory of an indexed file, or one `Names` finds, via `xdg-open`. |
| `FileText` | `(s path) → s` | Returns extracted text of an indexed text file, document, or session transcript (not images or scanned-only PDFs). |

### `Status` keys

| Key | Type | Meaning |
|---|---|---|
| `model_loaded` | `b` | Whether the model is loaded in memory. |
| `indexing` | `b` | Whether indexing is queued or running (`false` while paused or power-held). |
| `paused` | `b` | Whether `PauseIndexing` is active. |
| `power_hold` | `s` | Power hold reason: `charger`, `power_saver`, or empty. |
| `indexed_files` | `t` | Files embedded during the current indexing run. |
| `indexing_rest` | `b` | Whether remaining parts of a long document are being indexed. |
| `partial` | `a(sstt)` | Partially indexed documents as `(path, unit, parts_done, parts_total)`. |
| `device` | `s` | Active OpenVINO device (e.g. `NPU`). |
| `files` | `x` | Total files tracked in the index. |
| `chunks` | `x` | Total chunks in the index. |
| `text_files`, `text_chunks`, `document_files`, `document_chunks`, `image_files`, `code_files`, `code_chunks`, `session_files`, `session_chunks`, `media_files`, `media_chunks` | `x` | Per-format file and chunk counts. |
| `sessions_unread` | `x` | Count of unreadable or unsupported vinoWhisper sessions. |
| `roots` | `as` | Canonical paths of indexed root directories. |
| `model_present` | `b` | Whether all enabled model files are present on disk. |
| `images_model_present` | `b` | Whether image models (vision and OCR) are on disk. |
| `media_model_present` | `b` | Whether media models (vision and audio) are on disk. |
| `ffmpeg` | `b` | Whether `ffmpeg` and `ffprobe` are available on `PATH`. |
| `fetching` | `b` | Whether `FetchModel` is running. |
| `fetch_done`, `fetch_total` | `t` | Downloaded bytes and total download size. |
| `fetch_error` | `s` | Last download error, or empty. |
| `index_bytes` | `t` | On-disk size of the SQLite database and WAL. |
| `model_bytes` | `t` | Total disk usage of downloaded model files. |
| `cache_bytes` | `t` | Disk usage of OpenVINO's compiled-model cache. |
| `last_checked` | `t` | Unix timestamp of the last root reconciliation (`0` if none yet). |
| `last_indexed` | `t` | Unix timestamp of the last index update (`0` if none yet). |
| `no_decoder` | `x` | Count of HEIC/HEIF/AVIF files skipped because `heif-convert` is missing, and SVG files because `rsvg-convert` is. |
| `missing_programs` | `as` | Programs that aren't installed and that something needs: `heif-convert`, `rsvg-convert` or `pdftoppm` with files waiting for them, `ffmpeg` with media on. |
| `model_changed` | `s` | Reason part of the index was dropped for re-indexing, or empty. |
| `encrypted` | `b` | Whether the on-disk index is encrypted. |
| `seal` | `s` | Sealing method: `tpm`, `host`, `keyring`, `memory`, or empty. |
| `tpm` | `b` | Whether systemd can seal keys to a TPM. |
| `encryption_error` | `s` | Reason the last encryption change failed or was refused, or empty. |
| `seal_broken` | `s` | Reason a previously sealed key failed to unseal at startup, or empty. |
| `seal_waiting` | `s` | Reason the key is temporarily unavailable (locked keyring, unreachable host helper, etc.), or empty. |
| `new_seal` | `s` | Backend used for new keys (`tpm`, `host`, or `keyring`). |

## Settings

Settings are stored in `~/.config/vinosearch/config.toml` (`vinosearch_shared::config::{default_path, Config}`):

```toml
exclude = ["~/Downloads"]
device = "NPU"
idle_unload_minutes = 5
index_busy_percent = 50
index_on_battery = true

[formats.text]
min_score = 0.65

[formats.images]
enabled = true
extensions = ["jpg", "png"]
min_score = 0.68

[formats.code]
enabled = true
min_score = 0.72

[formats.sessions]
enabled = true

[encryption]
enabled = true
allow_host_key = false
```

The runner polls `config.toml` periodically and applies changes live:

| Key | Effect |
|---|---|
| `exclude` | Drops newly excluded paths and stops watching them (defaults to `config::DEFAULT_EXCLUDE`). |
| `device` | Unloads the current model and loads on the new device on the next job or query. |
| `idle_unload_minutes` | Applies on the next idle wait (`0` keeps the model loaded). |
| `index_busy_percent` | Caps device time for background indexing (1–100, default `50`; halved on battery). |
| `index_on_battery` | `false` pauses indexing on battery (`power_hold = "charger"`). Default `true`. |
| `remember_searches` | `false` deletes recent searches and stops adding them; saved ones stay. Default `true`. |
| `formats.images.enabled`, `formats.images.extensions` | Drops disabled images and scans roots for newly enabled extensions (default off). |
| `formats.code.enabled` | Drops code when off and scans roots when enabled (default off). |
| `formats.sessions.enabled` | Drops or scans `.vwsession` files and adds/removes vinoWhisper's session directories (default off). |
| `formats.text.min_score`, `formats.images.min_score`, `formats.code.min_score` | Cosine threshold for results on the next query (defaults `0.65`, `0.68`, `0.72`). |
| `encryption.enabled`, `encryption.allow_host_key` | Converts the database in place without re-indexing (default off). |

CLI flags and environment variables (`--device`, `--idle-unload-minutes`, `VINOSEARCH_IDLE_UNLOAD_MINUTES`) override `config.toml`. Unparseable config files are ignored without modifying state.

## Trying it

```bash
busctl --user call dev.vinosearch.Runner /control dev.vinosearch.Control1 Status
busctl --user call dev.vinosearch.Runner /control dev.vinosearch.Control1 Reindex s ~/Documents
busctl --user introspect dev.vinosearch.Runner /control
```
