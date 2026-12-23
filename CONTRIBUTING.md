# Contributing

Issues and pull requests are welcome. Before opening a pull request, run:

```
cargo fmt --all
cargo clippy --workspace --target x86_64-pc-windows-gnu   # needs gcc-mingw-w64 for SQLite
cargo test --release -p d4dps-core
```

To run the app on Windows, go to `crates/app` and run `npx @tauri-apps/cli@2 dev`. On other systems, set `D4DPS_REPLAY=<video or folder>` and the engine reads that instead of the screen. Without it, the engine runs a synthetic dummy.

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

## Resolution and aspect ratio

Nothing assumes a resolution, an aspect ratio or a fixed HUD position.

- **Damage numbers.** They are read inside a screen-relative area that runs from the top of the screen to just above the skill bar. The expected glyph height comes from the screen height times the UI scale setting, with a wide range (10 to 48 px at 1080p). Templates are normalized, so one set covers all sizes.
- **Activity detection** (Pit, Tower, Nightmare Dungeon, Echoing Hatred, Helltide, training grounds). It searches the right half of the screen (top 60%) for a reference crop of the tracker title or zone name, at 0.6x to 1.6x the taught size. After a hit, it checks that spot first. The search runs on its own thread (about 70 ms per marker at 3440x1440), one marker per second, so it doesn't touch the 60 fps path.
- **Coverage.** The built-in markers were taken from 3440x1440 screenshots. They were tested on those screenshots and on versions rescaled to 2560x1080 and 1920x1080, cropped to 16:9, with the HUD shrunk and shifted, and with a 16:9 HUD on an ultrawide screen: 45 of 45 correct. If your layout still misses one, use **Settings > Activities > Teach this activity** while the tracker is visible.

## Damage taken, deaths and run details

- **Life globe** (`vitals.rs`). The gargoyle beside the globe is a marker, and the globe sits at a fixed offset from it. Every frame reads a strip down the middle of the globe: red is life, a purple tint is the barrier. A drop counts only while the gargoyle shows at full brightness, so fades and loading screens don't count, and readings with something in front of the globe (cursor, tooltip) are dropped.
- **Barrier.** Layers also expire on their own, as large instant drops. Only drops of up to 25% of maximum life count as absorbed damage.
- **Death.** The HUD disappears the moment you die, often with life still on the globe, and "You have died" comes up a second or two later. Its skull is a marker, searched once a second while the globe is gone. The death is dated back to when the globe went away, and the life left then counts as taken. An empty globe for 0.4 s counts too.
- **Floor and tier** (Pit and Tower). Once a second, `run_info` finds "Pit Depth" / "Tower Floor" and "(Tier" and reads the number after them with the damage glyph templates.
- **Boss fights** (everywhere). The marker is only the start of the tracker line, "Slay the", so any boss name works ("Slay the Boss" in the Pit, "Slay the Echo of Mephisto"). Its two halves are also scored on their own, which rejects "Slay enemies to summon a Guardian". Bosses can die in seconds, so `BossWatch` looks five times a second on its own thread, at the size the HUD is known to have; two looks in a row start a fight. The fight counts the hits from the last look without the line until the line is gone, and its time runs from the first to the last of them (at least 1 s for DPS). It is over when the line has been gone for 3 s with the HUD visible. While the line shows, pauses of up to 60 s between hits don't end the session (immune phases). A session with a boss fight is saved however short it is. A quest that says "Slay the ..." counts too. The Tower's boss line is assumed to read the same as the Pit's.
- **Walking** is more than 2 s between two hits. **Loading** is the HUD gone and dark for at least 0.5 s. **Dead** is from a death until the HUD is back. Everything else is fighting.

`cargo run --release -p d4dps-core --example run_scan -- crates/app/markers crates/app/templates <video or .png files>` prints all of it.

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
- **The game's 64-bit overflow** ("-9,223,372,036,854,775,808") is read as a marker and never added to a total. The session shows "overflow seen". It is only read when its color class is counted.
- **Very large real hits** always count. A session whose biggest hit is 100× or more its median hit is marked "outlier hit", for context in comparisons only.

What the Pit recording showed about colors:

- **Normal hits** are pale yellow, hue about 54-58.
- **"Vulnerable"** is a label shown above a normal yellow number, not a separate number color.
- **Crits** were seen once as a saturated orange-yellow number (about RGB 243,179,42), and once as a larger number in normal yellow.
- **White and grey numbers** (M and k values) show up alongside. They are counted by default (Settings > Count white numbers).

When reading a video, ffmpeg decodes untagged HD video as BT.709, because recorders often leave the color space unset. Without that, hues shift by about 5 degrees.

Replay of the 3:15 Pit recording (30 fps) counted 200 yellow hits. On spot-checked frames about 6 of 8 visible yellow numbers were read per frame. Most misses are numbers on a pale background that has the same color. Activity detection found the Pit in every 5 s sample where the tracker was on screen, and no activity in town, in menus or on loading screens. Menus and loading screens hide the tracker, so a run stays one session until it is cleared, left (back in town after a loading screen) or Diablo IV closes. Damage is not read while the inventory is open, because its gold total looks like a damage number.

```
d4dps replay clip.mp4 --events events.jsonl
```

## Releases

Releases are cut with release-please and built by GitHub Actions. Only builds signed with the project's updater key are offered as in-app updates; a fork's builds check the same feed but cannot publish to it.
