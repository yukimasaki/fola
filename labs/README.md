# Flutto Labs

Labs is a development-only host for small, per-path choice menus and Details columns.
Build the optimized developer executable with `cargo build --locked --release -p arke-app --bin flutto --features labs` (ARKE_CHANNEL unset or dev).
Distribution builds omit the feature. The build script rejects Labs on other channels.
Test both configurations with `cargo test --locked -p arke-app --lib --features labs -- labs settings_search::the_pages_are_listed texts::tests:: --test-threads=1` and the same command without `--features labs`.

## Try a change without rebuilding

1. Open Settings → Flutto Labs. The first launch seeds the star-rating sample in the active profile's Labs directory next to settings.json. Existing scripts are left alone. Guest profiles and benchmarks skip initialization.
2. Edit the installed `plugins/star-rating/main.rhai` (for the main Windows profile, `%APPDATA%\Flutto\Labs\plugins\star-rating\main.rhai`). For example, change width to 140.
3. Reload scripts on the Labs page. Right-click a folder or a supported media file, select a rating, and check the last Details column. Clear it from the same menu. Toggling the experiment off hides the menu and column while retaining values.

## Add an experiment

Copy the sample to a new sibling directory, reload and enable it. Directory names are unique IDs of 1–48 ASCII letters, digits, underscores or hyphens. Use trusted local scripts only. The host runs Rhai on a background worker on initialization, reload and toggle. It does not pass paths or expose file APIs to the script. Each UTF-8 script (up to 16 KiB, 5,000 operations) returns one map:

```rhai
#{
    title: "Review",
    width: 120,
    choices: ["Pending", "Done"],
    folders: true,
    extensions: ["jpg", "png"]
}
```

Title is up to 40 characters (`labs.rating` selects the translated rating label). Width is 64–240 logical pixels. Supply 1–12 labels of up to 32 characters each. The stored value is the 1-based index, so keep the order stable. Empty extensions allow all file types. Failed scripts are listed in Settings and skipped.


## Built-in experiments

- Star ratings apply to folders and the media extensions listed in the star-rating script. Click a star again to clear it. In a flat, ungrouped Details view, click Rating to cycle through descending, ascending and normal order. The sorted view is cached per pane. Selection stays keyed by name.
- Add up to 32 labels (32 characters each) under Flutto Labs. Use the Tags submenu to toggle a label across the selection. The × button deletes an unused label. The tags script reserves an empty choices array for the labels stored in the profile.
- Use a standalone expression such as `rating:5`, `rating:>=4`, `rating:<3` or `tag:work`. Comparisons apply to rated items only. Folder filtering uses the current listing. Subfolder and computer searches check cached candidate paths in the background, return up to 5,000 matches and skip missing paths. They do not require a new content index.
- Labs follows reported rename pairs, including descendant paths, and uses operation undo records for moves. Offline moves, delete/recreate and moves without a notification or recorded destination may leave stale paths. A reused path can inherit a stale value.
- Windows only: right-click one media file and choose Rating to replace the local rating with System.Rating. Writing requires the separate opt-in under Flutto Labs and an explicit overwrite from the same menu. This operation modifies the original file. An empty rating clears the target rating. The two directions are manual. Support depends on the file's Windows property handler. Handlers run in a child process. Folder ratings and tags stay local.
- Performance measurement starts off. Enable it for a session, navigate, rate, sort or search and reopen Labs. Switch off to reset. Process working set and change from baseline include other activity. Listing time is the service's total. folder/frame runs from a navigation request to the next frame after the new listing is rendered. Compare similar runs with each experiment on and off. Per-column times measure construction of visible cells, not GPU time. Search and save timings include scheduling. Cache size is serialized data size, not heap memory.

The host stores settings and path assignments in `Labs/data.json` (8 MiB maximum). Paths and labels are plain text. There is no automatic cleanup. The host does not scan file contents or fetch Windows ratings when opening a folder.

## Media experiments

The four built-in switches under Flutto Labs are off initially. Resolution and duration enable the native Dimensions and Length columns, preserving their independent app and folder settings. Aspect ratio and codec add sortable columns in flat, ungrouped Details views and extra rows in the preview pane. Ratio is the reduced width to height of the displayed pixel grid. A typical HEVC stream reads H.265 (HEVC). Unsupported fields remain empty.

The search panel lists enabled Labs filters below Contents. Choosing a preset or profile tag replaces the current query. Clear it with the chip's × or Clear filters. These filters are standalone and do not combine with name text or other filters.

A standalone expression works even with columns hidden. Examples include width:>=3840, height:<1080, resolution:1920x1080, duration:>30m, ratio:9:16, codec:H.265, codec:HEVC and codec:AVC. Duration accepts integer seconds, minutes (m) or hours (h). Media queries cover still images and videos, with duration and codec restricted to video. The native Length column can additionally show audio.

Folder filtering and subfolder search can read headers on demand. The network thumbnail setting also controls network reads. Online-only placeholders are skipped. This PC matches the in-memory cache only, rechecking size and modification time of candidate files. The cache holds up to 8192 paths for the running process. No media metadata is written into the files or the Labs JSON. Windows properties and the native Media Foundation type are queried inside the existing media host.
