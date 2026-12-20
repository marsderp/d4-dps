# D4 DPS

A DPS meter for Diablo IV that reads only the screen. No memory reading and no injection: it captures the desktop, finds the floating damage numbers, reads them with fixed-font template matching, and sums them. Windows only, because Diablo IV has no macOS or Linux build.

- **Live view.** Rolling DPS, fight total, hits, biggest hit, peak DPS, and recent hits colored by type (normal, critical, vulnerable).
- **In-game overlay.** Shows `DPS: #.## M/B/T/Q` at the top left by default, because the minimap is top right. It is click-through, left out of screen capture, and shown only while Diablo IV is focused.
- **Sessions.** A fight ends after 10 s without hits. A whole Pit, Tower, Nightmare Dungeon, Echoing Hatred or Helltide visit stays one session with no idle cutoff. It ends on "Dungeon cleared", when you are back in town (HUD showing, tracker gone after a loading screen) for 5 s, 20 s after leaving a Helltide, or when Diablo IV closes. Sessions are stored locally in SQLite.
- **Compare.** Pick two sessions and compare DPS over time or total damage, aligned at the first hit, either as absolute values or as B as a % of A.
- **Records.** Highest hit, peak DPS, best average and most damage, plus the top 10 hits and lifetime totals.
- **Tray and hotkeys.** F9 shows or hides the window and F10 ends a fight; both are configurable. The app can open on startup, minimize to the tray, and exit from the tray.
- **Updates.** In-app updates work the same way as in nidi: a minisign-signed `latest.json` on the `d4dps-latest` release of the public `marsderp/packages` repo, plus a manual "Check for updates" in Settings and the tray. Installs go through Scoop.
- **Portable.** `D4DPS_<version>_x64_portable.exe` runs from any folder without installing. Outside Program Files the app is portable: settings, markers and sessions go to a `data` folder next to the exe (copied once from an earlier installed copy), updates replace the exe in place after the signature check and relaunch it, and "Open on startup" points at wherever the exe is now. It needs the WebView2 Runtime, which Windows 11 and current Windows 10 include.

## Requirements

- Windows 10 2004 or later. That version is needed to keep the overlay out of the capture.
- Diablo IV in **borderless windowed** mode. Exclusive fullscreen draws over the overlay.
- Combat text on, which is the default.

## Resolution and aspect ratio

Nothing assumes a resolution, an aspect ratio or a fixed HUD position.

- **Damage numbers.** They are read inside a screen-relative area that runs from the top of the screen to just above the skill bar. The expected glyph height comes from the screen height times the UI scale setting, with a wide range (10 to 48 px at 1080p). Templates are normalized, so one set covers all sizes.
- **Activity detection** (Pit, Tower, Nightmare Dungeon, Echoing Hatred, Helltide, training grounds). It searches the right half of the screen (top 60%) for a reference crop of the tracker title or zone name, at 0.6x to 1.6x the taught size. After a hit, it checks that spot first. The search runs on its own thread (about 70 ms per marker at 3440x1440), one marker per second, so it doesn't touch the 60 fps path.
- **Coverage.** The built-in markers were taken from 3440x1440 screenshots. They were tested on those screenshots and on versions rescaled to 2560x1080 and 1920x1080, cropped to 16:9, with the HUD shrunk and shifted, and with a 16:9 HUD on an ultrawide screen: 45 of 45 correct. If your layout still misses one, use **Settings > Activities > Teach this activity** while the tracker is visible.

## Layout

```
crates/core   pipeline: capture (DXGI Desktop Duplication), color mask, components,
              template OCR, K/M/B/T/Q parsing, tracker, DPS, sessions, activity markers
crates/cli    d4dps: replay, bench, calibrate, label-glyphs, live (console)
crates/app    Tauri v2 app: engine thread, overlay, tray, hotkeys, updater, SQLite store, ui/
```

The app's UI is plain HTML, CSS and JS in `crates/app/ui`, with no build step.

## How the pipeline works

1. **Capture.** Copy only the damage area (ROI) of each new desktop frame to a staging texture. Once a second, copy the full frame for activity detection.
2. **Mask.** A 32×32×32 color lookup table classifies each pixel as normal, critical, vulnerable or white. Strong pixels seed components and weak pixels connect them, so thin serifs stay attached.
3. **Components.** Find 8-connected components. Glyphs of two overlapping numbers that touch are split apart again.
4. **OCR.** Group glyphs into lines and match each one against the templates on a 10×14 grid. A dot or comma is told apart by its shape and its position against the baseline.
5. **Parse.** Values are exact u128: `92.4B`, `147B`, `2,556k` and `3,354M` all work.
6. **Track.** Match numbers across frames with a motion gate and a majority vote. A number is counted once it has been read 4 times and is frozen after 120 ms, so nothing is counted twice.
7. **DPS.** Compute rolling-window DPS, fight and session totals, peak DPS and the biggest hit.

**Accuracy on the synthetic dummy bench:** total within about 4% of truth, and 77 of 79 hits counted. It takes about 3 ms per frame at 1440p in a release build. Run `cargo run --release -p d4dps -- bench` to check.

## Calibration

The bundled glyph templates live in `crates/app/templates` and come from three sources:

- **0-9, B, M and k:** cut from 3440x1440 screenshots, plus `<char>@<n>.png` variants from a 1440p Pit recording.
- **T:** cut from a screenshot of another player's game ("112,542T", "1,638T").
- **K:** **provisional and unverified.** It was rendered from FreeSerif, the closest system font to the game's digits, because uppercase K hasn't been seen in game yet (the game writes thousands as "2,556k").

There is no Q template. The game shows huge hits as thousands of T, such as "2,035,702T". To replace or add a template from a screenshot or a video frame:

```
d4dps label-glyphs shot.png --box x,y,w,h --text "1.23T" --out templates [--variant]
```

Number formats:

- **Abbreviated** (the default): "92.4B", "1,638T", "2,035,702T". Values are exact u128. The meter's own display goes on past T to Q, Qi, Sx and Sp, then switches to scientific notation.
- **Full numbers** ("104,676,656"): turn on **Settings > Game shows full damage numbers**. Totals are then exact to the last digit.
- **The game's 64-bit overflow** ("-9,223,372,036,854,775,808") is read as a marker and never added to a total. The session shows "overflow seen". It is only read when its color class is counted, and white is off by default.
- **Very large real hits** always count. A session whose biggest hit is 100× or more its median hit is marked "outlier hit", for context in comparisons only.

What the Pit recording showed about colors:

- **Normal hits** are pale yellow, hue about 54-58.
- **"Vulnerable"** is a label shown above a normal yellow number, not a separate number color.
- **Crits** were seen once as a saturated orange-yellow number (about RGB 243,179,42), and once as a larger number in normal yellow.
- **White and grey numbers** (M and k values) show up alongside. They are not counted by default.

When reading a video, ffmpeg decodes untagged HD video as BT.709, because recorders often leave the color space unset. Without that, hues shift by about 5 degrees.

Replay of the 3:15 Pit recording (30 fps) counted 200 yellow hits. On spot-checked frames about 6 of 8 visible yellow numbers were read per frame. Most misses are numbers on a pale background that has the same color. Activity detection found the Pit in every 5 s sample where the tracker was on screen, and no activity in town, in menus or on loading screens. Since menus and loading screens hide the tracker, a run stays one session for 30 s after the tracker was last seen.

```
d4dps replay clip.mp4 --events events.jsonl
```

## Development

```
cargo test --release -p d4dps-core
cargo run --release -p d4dps -- bench
cargo clippy --workspace --target x86_64-pc-windows-gnu   # needs gcc-mingw-w64 for SQLite
```

To run the app on Windows, go to `crates/app` and run `npx @tauri-apps/cli@2 dev`. On other systems, set `D4DPS_REPLAY=<video or folder>` and the engine reads that instead of the screen. Without it, the engine runs a synthetic dummy.

## Releases

These follow nidi's flow:

- `release-please.yml` keeps a release PR open. Merging it tags `vX.Y.Z` and calls `release.yml`.
- `release.yml` builds the `.msi` on `windows-latest` and attaches it and the portable exe (the same `d4dps-app.exe` the .msi installs) to the release. If Azure Artifact Signing secrets exist, the build is signed with them.
- `publish-updates.yml` collects the `.msi` and portable exe (`.github/scripts/prepare-release.sh`), signs both for the updater when the key exists and writes `latest.json` (the portable exe is the `windows-x86_64-portable` platform), then runs the shared action `marsderp/packages@main` in the same job. That step puts the `.msi` on the `d4dps-v<version>` release of `marsderp/packages`, points `bucket/d4dps.json` in `marsderp/scoop-bucket` at the portable exe, and replaces `latest.json` on the `d4dps-latest` release last. The full scheme, shared by all marsderp apps, is in the `marsderp/packages` README.

Install: `scoop bucket add marsderp https://github.com/marsderp/scoop-bucket`, then `scoop install marsderp/d4dps`.

Repository secrets:

| Name | Use |
| --- | --- |
| `RELEASE_TOKEN` | Fine-grained PAT, Contents read and write on `marsderp/packages` and `marsderp/scoop-bucket`. Without it nothing is published. |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Updater signing key (`npx @tauri-apps/cli signer generate`). Put the public key in `crates/app/tauri.conf.json` `plugins.updater.pubkey`. Until both are set there is no update feed and the app does not offer updates; Scoop still works. |
| Azure `AZURE_*` secrets | Optional code signing, same as nidi. |

The feed URL in `plugins.updater.endpoints` is baked into every installed copy, so do not rename `marsderp/packages` or the `d4dps-latest` release.

## Limits

- Only numbers that appear on screen can be counted. Damage hidden by other numbers, effects or the HUD is missed, so totals tend to be a little low.
- Rounded suffixes (`92.4B`) lose precision below the shown digits.
- Damage over time is counted only when it shows as numbers.
- White numbers are counted by default, because they can be the biggest hits. Turn off **Settings > Count white numbers** if numbers that are not yours get counted.
