---
title: Using it
nav_order: 3
---

# Using it

- KDE Plasma: press `Alt+Space` to open KRunner. Results appear under **vinoSearch Text**, **vinoSearch Documents**, **vinoSearch Images**, **vinoWhisper sessions**, and (for `code:` queries) **vinoSearch Code**.
- GNOME: search from the GNOME Shell overview (available starting on the next login).
- Sway, Hyprland, COSMIC, and other Wayland desktops: see [Other Wayland desktops](#other-wayland-desktops).
- Terminal: see [The CLI](#the-cli).

Queries require at least 3 characters. Pressing `Enter` opens the matched file at its location:

- Text files open at the matching line in your configured or default editor.
- PDFs open at the matching page in Okular, Evince, Atril, Xreader, Papers, Zathura, qpdfview, MuPDF, or the PDF viewer of Firefox or a Chromium-family browser (Chrome, Chromium, Brave, Edge, Vivaldi).
- Audio and video files play from the matching timestamp in mpv, VLC, or Celluloid.
- vinoWhisper sessions created from an indexed recording play that recording from the matched timestamp; choose **Open transcript** to open the text instead.
- Other file types and players without a start-time flag (Haruna, Totem, Showtime) open at the beginning.

See [Opening at the match](dbus.md#opening-at-the-match) for the full list of supported editors, viewers, and players.

## Filters

Say what kind of file you want in the query and vinoSearch filters by it. The words left over are what it searches for, so "pdfs about the lease over 5 mb" looks for "the lease" in PDFs over 5 MB. With nothing left over, as in "pdfs over 5 mb", it lists the matching files, newest first.

| Filter | Wording |
|---|---|
| Type | `pdfs`, `photos` (or `pictures`, `images`), `videos`, `audio files`, `spreadsheets`, `presentations`, `documents`, first in the query |
| Size | `over 5 mb`, `under 100 kb`, `larger than 1 gb`, `smaller than 2 mb` |
| Modified date | `from today`, `from yesterday`, `from last week`, `from this month`, `from the last 3 days`, `since yesterday`, `older than 2 years` |
| Month or year | `from march 2024`, `from 2024`, `since march`, `before 2023`, `between march and june 2023`, `modified in 2024` |
| Photo taken | `taken in june 2024`, `taken last week`, `taken before 2020`, in a query that starts with `photos`, `pictures` or `images` |
| Camera | `taken with my iphone`, `shot on a canon eos r6`, in the same queries |
| Resolution | `over 12 megapixels`, `under 2 mp` |
| Folder | `in Downloads`: an indexed folder, or one directly inside it |
| Left out | `not screenshots`, `except invoices`, `excluding videos`, in a query that starts with a type or `files` |
| Length | `longer than 10 minutes`, `shorter than 1 hour`; `over 10 minutes` after `videos` or `audio files` |

- Filters go at the end of the query or right after the type. Join two with `and` if you like: "videos over 1 gb and from last month".
- `files` means any type: "files over 100 mb".
- `last week` is the last 7 days, `last month` the last 30 and `last year` the last 365. `this week` starts on Monday.
- A month with no year is the latest one to have started. Short names such as `mar` need a year after them.
- "revenue in 2024" is searched as typed, since the year is usually about the content. Use `from 2024` or `modified in 2024` to filter.
- Folder names can be in any case. If two folders share a name, both are searched. "borrow checker in rust" is limited to a folder called `rust` if you have one. To search for the exact words instead, put the query in quotes.
- A MB is 1,000,000 bytes.
- Dates are when a photo was taken, if the photo says, and otherwise when the file was last modified. `modified` always means the file, and `taken` leaves out photos with no date in them, such as most screenshots.
- A camera only counts if a photo in the index was taken with it, so "photos taken with grandma" is searched as typed. The maker, the model or part of either will do.
- Only indexed files are found, so "videos over 1 gb" needs audio and video turned on in **File types**. The search window and the CLI say so when they're off. With **Find by name** on, files that aren't indexed are found too, by type, size, modified date and folder.
- `except invoices` leaves out files with "invoice" or "invoices" in their name. Files that only mention invoices stay. List several with `and`: "pdfs except invoices and receipts".
- `not screenshots` leaves out images whose name or folder says "screenshot". A renamed screenshot still shows.
- `not` needs a plural after it, so "images not loading" is searched as typed.
- Sizes, dates and lengths can't be left out: use `under 5 mb`, not "not over 5 mb".
- Only English wording is understood.

These are searched as typed, with no filters: questions ("how to upload files over 5 mb") and anything in quotes. The CLI prints the filters it used.

### In code

`code:` queries have a language filter, and take the date and folder filters above:

| Query | Finds |
|---|---|
| `code: retry a download in python` | "retry a download" in Python files |
| `code: python function to retry` | "function to retry" in Python files |
| `code: parse config from last week` | "parse config" in code modified in the last 7 days |
| `code: parse config in backend` | "parse config" in code in the folder `backend` |

- `.h` files count as both C and C++.
- A language goes before a folder of the same name.
- Sizes, lengths and "older than" are searched as typed, since "delete rows older than 30 days" is about what the code does.
- A question can have a language, as in "code: how do I retry in python", but no other filter.

## All results

Select **Show all results** on a KRunner match, or click the vinoSearch icon next to GNOME Shell results, to open the search window (`vinosearch-settings`). It shows matching files with image thumbnails, snippets, line or page numbers, and filters for category, folder, date, and file type.

Press `Enter` or double-click a result to open it. Action buttons at the bottom provide **Open folder**, **Copy file** (requires `wl-copy`) and **Find similar**.

With **Find by name** on in **File types**, files whose contents aren't indexed are listed last, under **Other files**, when their name has every word you typed. See [Other files, by name](how-it-works.md#other-files-by-name).

To open or copy several results at once, select them as in a file manager:

- `Ctrl`+click adds a result or takes it out, and `Shift`+click selects everything up to it.
- `Shift` with the arrow keys selects from the current result.
- `Ctrl+A` selects every result shown, once you are in the results and not the search box.

`Enter` opens them all, asking first for more than ten, and `Ctrl+C` copies them.

**Find similar**, also an action on KRunner matches, lists the 30 indexed files most like the selected one. Text, documents and sessions are compared with each other, code with code and images with images. It isn't available for audio and video. To go back to your search, click the file's name above the results.

[Filters](#filters) typed in the query show above the results. Click one to take it out of the search box and search again.

### Recent and saved searches

While the box is empty, the window lists your saved searches and your last 50. Click one, or press `Up` or `Down` and then `Enter`, to run it again with the filters it had. Only the words and filters are kept, not the results, so a saved "pdfs from this week" always means the current week.

- A search counts as recent once you open or copy a result, or its results have been on screen for 2.5 seconds.
- **Save search**, or `Ctrl+D`, keeps it. Do it again to undo.
- `Shift+Delete` removes the selected one from the list.
- Turn off **Recent searches** on the **Search** page in settings to forget them. Saved ones stay.

### Example searches

While the box is empty, the window also shows a few searches to try. Click one to run it. The ones for photos, documents, code, and audio or video only show when that file type is on:

| Search | What it shows |
|---|---|
| `how do I renew my passport` | Ask a question |
| `photos of a beach at sunset` | Describe a photo |
| `pdfs from this year over 1 mb` | Filter by type, date and size |
| `videos longer than 10 minutes` | Filter by length |
| `code: retry a failed download in python` | Search source code |
| `"boat insurance"` | Find exact words |
| `meeting notes from last week` | Filter by date |
| `files from this month` | List files, newest first |

You can also launch the search window directly with `vinosearch-settings --search "query"`, via the **App menu** toggle under **Integration**, or from the **Search Files** action in Flatpak.

## The tray icon

While indexing is active, a tray icon shows the number of indexed files and offers **Pause indexing** / **Resume indexing**, **Settings…**, and **Quit**. Clicking the icon opens Settings. It stays hidden during brief updates and hides automatically when indexing finishes (on GNOME, it requires the AppIndicator extension).

## Other Wayland desktops

`vinosearch menu` prompts using the first available dmenu-style launcher (`fuzzel`, `wofi`, `rofi`, `tofi`, or `bemenu`) and opens your pick. Bind it to a shortcut:

```
# sway
bindsym $mod+s exec vinosearch menu

# Hyprland
bind = SUPER, S, exec, vinosearch menu
```

Pass `--launcher "rofi -dmenu -i"` (or set `VINOSEARCH_LAUNCHER`) to use a custom dmenu command. Queries run against the background service.

## The CLI

```bash
vinosearch search "how do I rotate the signing key"
vinosearch search "code: retry a failed download"   # search source code only
vinosearch search "code: retry in python"            # and only Python
vinosearch search "pdfs from last week over 5 mb"    # filter by type, date and size
vinosearch search --json "boat insurance"            # as JSON, for scripts
vinosearch similar ~/Pictures/IMG_2041.jpg           # find visually similar indexed photos
vinosearch similar ~/Documents/lease.pdf             # find indexed text and documents like this one
vinosearch read-text screenshot.png                  # print extracted OCR text
vinosearch estimate ~/Development                    # estimate indexing duration and size
vinosearch doctor                                    # verify NPU, driver, and runtime
vinosearch doctor --json                             # as JSON: {"checks": [...], "failed": [names]}
```

`search --json` and `similar --json` print one object on stdout; timings stay on stderr:

```json
{
  "filters": ["pdfs"],
  "results": [
    {
      "path": "/home/me/Documents/lease.pdf",
      "kind": "document",
      "score": 0.8123,
      "snippet": "The tenant may end the lease with...",
      "unit": "page",
      "at": 3,
      "mtime": 1766870400,
      "copies": []
    }
  ],
  "names": ["/home/me/Archive/boat-insurance.zip"]
}
```

- `kind`, `unit`, `at` and `mtime` mean what they do in [`Search` over D-Bus](dbus.md#devvinosearchcontrol1). `at` is 0 when there is no position.
- `score` is `null` when the query is filters alone, since nothing is scored.
- `copies` lists other indexed files with the same content.
- `names` lists files found by name alone, best first, when **Find by name** is on in **File types**. It is empty for `similar`.
- Files deleted since they were indexed are left out.
- No matches is an empty `results` and exit code 0.

Run `vinosearch --help` for all subcommands and flags.
