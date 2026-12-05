# Owner steps: make a map and put it on the website

The short checklist for the owner. Run every command from the repo folder
(`D:\files\Contracted projects\IdeaProjects\DarkWar-map-in-onepohto`) in PowerShell.

Website: https://crrrowz.github.io/darkwar-map-stitcher/

## 1. Start the app

```powershell
$env:CARGO_BUILD_JOBS = "4"
pnpm tauri dev
```

## 2. Capture the map (once per level)

1. Open Dark War Survival (PC) and set the zoom level you want (L1 or L2). Do not zoom
   during a run.
2. In Map Stitcher, pick the game window and press **Run — make the map**.
3. Do not touch the mouse while it runs. To stop: **F9**, or move the mouse, or switch
   windows.
4. When it finishes it writes `output\<date>_<level>` (for example
   `output\20261206-101500_L1`) and opens the map in Chrome.
5. Look at the map. If it is broken (gaps, staircase, holes), do NOT publish it: rename the
   folder (for example `broken-20261206-101500_L1`) and send a screenshot + the folder name
   to the reviewer.

Repeat for the other level.

## 3. Publish to the website (one command)

```powershell
.\scripts\publish-map.ps1 -Push
```

- It finds the newest finished L1 and L2 maps in `output\` and publishes only the ones newer
  than the website's.
- The previous map of a level goes to `backups\maps\` and is deleted after 3 days.
- Preview first without changing anything: `.\scripts\publish-map.ps1 -WhatIf`
- Publish one folder by hand: `.\scripts\publish-map.ps1 -OutputDir "output\<folder>" -Push`
  (replace `<folder>` with the real folder name).

## 4. Check the website

Wait 1 to 3 minutes, open the website and press **Ctrl + F5** (reload without cache).
Switch between **L1** and **L2** with the buttons at the top.

## 5. After a code change (only when the reviewer says so)

```powershell
git push origin main
```

## Common mistakes

| You see | Fix |
| --- | --- |
| `Illegal characters in path` | You typed `<capture_id>` literally; use the real folder name, or run without `-OutputDir`. |
| Website still shows the old map | Wait 3 minutes, then Ctrl + F5. |
| A level button does nothing | That level was never published; capture it and run the publish command. |
| `already up to date` | No newer finished map in `output\` for that level. |
