# D4 DPS

A damage meter for Diablo IV. It reads the damage numbers on your screen and shows your DPS in a small in-game overlay. It doesn't read game memory, inject anything or change game files.

D4 DPS is a fan project. It is not affiliated with or endorsed by Blizzard Entertainment. Diablo is a trademark of Blizzard Entertainment, Inc.

<img src="https://raw.githubusercontent.com/marsderp/packages/main/d4dps/screenshots/live.png" alt="D4 DPS: rolling DPS, fight total, hits, biggest hit, peak DPS and recent hits" width="800">

## Features

- In-game overlay with live DPS, shown only while Diablo IV is focused. After a fight it shows that run's average and a DPS sparkline.
- Every fight is saved. A whole Pit, Tower, Nightmare Dungeon, Echoing Hatred or Helltide run is one session.
- Deaths and damage taken in every session, with a log over time. Damage taken is a share of your maximum life, read from the life globe.
- Boss fights, anywhere the tracker says "Slay the <boss>", marked on the chart with their time and DPS.
- Pit and Tower runs: tier, a split per floor, and time spent fighting, walking and loading, all marked on the chart.
- Compare two sessions, and keep records of your biggest hit, peak DPS and best average.
- Any resolution and aspect ratio, ultrawide included.

## Install

With [Scoop](https://scoop.sh):

```powershell
scoop bucket add marsderp https://github.com/marsderp/scoop-bucket
scoop install marsderp/d4dps
```

Update with `scoop update d4dps` (the app also updates itself), and remove it with `scoop uninstall d4dps`.

Without Scoop, download `D4DPS_<version>_x64_portable.exe` from the [latest release](https://github.com/marsderp/packages/releases?q=d4dps&expanded=true) and run it from any folder. It keeps its data in a `data` folder next to the exe. The `.msi` on the same page installs it instead. More on the [app page](https://github.com/marsderp/packages/tree/main/d4dps).

## Requirements

- Windows 10 2004 or later, or Windows 11.
- Diablo IV in **borderless windowed** mode, so the overlay can show.
- Combat text on (the game's default).

## Usage

Start D4 DPS and play. It sits in the tray and reads damage only while Diablo IV is in front.

| Key | Action |
| --- | --- |
| F9 | Show or hide the window. Right after a fight, opens that run. |
| F10 | End the current fight and save it. |

Both keys can be changed in Settings. If an activity isn't recognized, use **Settings > Activities > Teach this activity** while its tracker is on screen.

## Limits

- Only numbers that appear on screen count. Numbers hidden by effects, other numbers or the HUD are missed, so totals tend to be a little low.
- Rounded numbers (`92.4B`) lose the digits the game doesn't show.
- Damage over time counts only when it shows as numbers.
- Diablo IV shows no numbers for damage you take, so it is measured from the life globe. Hits healed within a few frames, and large hits absorbed by a barrier, are missed. The globe is found only in the keyboard and mouse layout with the skill bar in the middle.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-3.0-or-later; see [LICENSE](LICENSE). Forks and modified versions you distribute must stay under the same license and ship their source.
