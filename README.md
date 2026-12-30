# Magma MCSR

Desktop app for [Magma MCSR](https://magmamcsr.com), the stats site for MCSR Ranked, the
competitive Minecraft speedrunning platform.

It shows the Magma website in its own window, and keeps your MCSR Ranked replays in the
background: official replays are only kept for 7 days, so the app downloads them while they
are still available and sends them to Magma for analysis.

## Download

Latest version, or pick one from the [releases](https://github.com/magma-mcsr/magma-app/releases):

- **Windows 10 and 11** (64-bit):
  [Magma-MCSR-Setup.exe](https://github.com/magma-mcsr/magma-app/releases/latest/download/Magma-MCSR-Setup.exe).
  If your browser says the file "isn't commonly downloaded", choose Keep (in Edge: click "...", then Keep).
  Windows may show "Windows protected your PC" because the installer is not code-signed yet.
  Click "More info", then "Run anyway".
- **Linux** (64-bit):
  [Magma-MCSR-x86_64.AppImage](https://github.com/magma-mcsr/magma-app/releases/latest/download/Magma-MCSR-x86_64.AppImage).
  Make it executable (`chmod +x Magma-MCSR-x86_64.AppImage`, or tick "Allow executing file as
  program" in its properties), then open it. If nothing happens, install the `fuse3` package.
- After that, the app keeps itself up to date.

## What it does

- Opens on its **Replays** tab: your recent matches, the players it syncs and the sync options.
  The gear in the title bar opens the app settings.
- Starts when you log in by default, in the tray, so replays keep being saved without opening it;
  the first-run notice says so. Turn it off in Settings. On Windows this is a value under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, on Linux a file in `~/.config/autostart`.
- Shows magmamcsr.com in its second tab, **Website**. To the website it looks like Microsoft Edge on
  Windows and like a WebKitGTK browser on Linux, with `MagmaApp/<version>` added to the user agent
  so Magma can tell visits from the app apart.
- Links to other websites open in your default browser, and `mailto:` links in your mail app.
  Files you download from the website are saved to your Downloads folder, as in a browser.
- When you close the window to the tray, the website is unloaded and only the background
  sync keeps running. Some Linux desktops (plain GNOME, for one) show no tray icon; there the
  first close shows a notification saying the app is still running, and opening the app again
  brings the window back.
- Downloads replays of the players **you** add, from the official public replay CDN, in the
  order you list them: if there are more than it can download, the top of your list comes first.
  The first player in your list (usually you) is also checked every 15 seconds for matches that
  ended in the last hour, so a match just played is uploaded within moments; "Check now" in the
  Replays tab does that check right away. These checks count toward the API limit below.
- When one of those just-played matches is analyzed, it shows a desktop notification (you can
  turn this off in Settings). Clicking it opens the match. Other players' matches never notify.
- Stays within the official limits however many players you add: replay downloads start at
  least 21 seconds apart (at most 3 a minute), and API requests at least 1.5 seconds apart (at
  most 400 per 10 minutes, below the official 500). If it is rate limited anyway (for example
  because you watch replays in game on the same connection), it waits as long as asked and
  slows downloads to one every 30 seconds for an hour. It identifies itself as
  `magma-app/<version>`.
- Uses the network connection the system picks, unless you choose one in the settings
  ("Network"). Only the app's own traffic is affected.
- Only downloads replays from the last 7 days that it has not handled before.
- Optionally saves a copy of each replay to a folder you choose (by default your MCSR Ranked
  replay folder, found by looking in the usual launcher folders, so copies show up in game).
- On first run, with no players listed yet, it looks for MCSR Ranked in the usual launcher
  folders (Prism Launcher, including Prism from Flathub on Linux, MultiMC, Modrinth, CurseForge,
  the official launcher). MultiMC and portable Prism can be unpacked anywhere, so it also looks
  one level into your home, Desktop, Downloads, Documents and Games folders and, on Windows, the
  drive roots for a folder with an `instances`
  folder and the launcher's program; there it only checks folder names. It then reads the
  first part of each instance's newest Minecraft logs (`logs/latest.log`, then a few older
  `logs/*.log.gz`), where Minecraft writes "Setting user: <name>" when it starts. The game does
  not need to be running. If it finds a name with a Ranked profile, it starts tracking that name
  right away and the Replays tab says so, explains what happens to the replays, and offers "Change
  name" and "Turn off". This happens once: a name you remove or change is never added back.
  Without a name found, nothing is tracked until you type one.
- Uploads each replay to Magma (`api.magmamcsr.com`) for analysis. **Analyses are public.**
- Shows players' faces (in the player list and next to names in your recent matches) from
  `minotar.net`, looked up by Minecraft UUID.
- Every 6 hours, unless "Share sync statistics" is off in Settings, sends Magma
  (`api.magmamcsr.com`) a report: a random install ID made on first run and kept in the settings
  file, the app version, whether sync is on, and the UUIDs of the players in your list. It contains
  nothing about your computer or accounts. The server stores a hashed IP with it, as it does for
  uploads.
- Checks this repository's GitHub Releases for updates (the Microsoft Store build asks the Store
  instead, and the Store installs it). A new version is installed when the app
  starts at login, or when you click "Update" in the title bar; it never closes on you
  while you are using it. The Store build also installs it when you quit from the tray. An update is only installed if it is signed with the Magma update
  key; release installers are built from this repository by GitHub Actions
  (`.github/workflows/release.yml`).
- Keeps a log of what held sync up (download limits, network and server errors, updates) in
  `magma.log` next to its settings, with times, match numbers and listed player names. It is never
  sent anywhere. Past 1 MB it starts a new one and keeps only the previous file.
- If Magma stops accepting an old version of the app, uploads pause (nothing is deleted) and the
  app asks you to update or quit.

## Where replays come from

- Replays are downloaded from MCSR Ranked's official public replay server, the same files the
  official site offers. Nothing is taken from anywhere else.
- Magma MCSR is a community project, not affiliated with MCSR Ranked.
- Replay sync depends on MCSR Ranked keeping replays publicly available. If that changes, sync
  may stop working.

## What it does not do

- It does not read any other files on your computer. It never opens launcher account files,
  which hold login tokens.
- It does not ask for your Minecraft, Microsoft or MCSR login.
- The website shown in the window cannot use any of the app's native features (your files,
  settings, replay sync). Only the app's own title bar, Replays tab and settings can.
- A link on the website can never open files or programs on your computer: only web links
  and `mailto:` links are passed on to the system.

## Where to look

| What | File |
|---|---|
| What gets downloaded, and when | `app/src-tauri/src/sync.rs` |
| What differs in the Microsoft Store build | `app/src-tauri/src/packaged.rs`, `app/msix/` |
| What gets sent to Magma | `app/src-tauri/src/upload.rs`, `app/src-tauri/src/report.rs` |
| Requests to the official API and replay CDN | `app/src-tauri/src/mcsr.rs` |
| Which pages may call native features | `app/src-tauri/capabilities/default.json` |
| Window, title bar and tray; where links and downloads go | `app/src-tauri/src/shell.rs` |
| Placing the window's parts on Linux | `app/src-tauri/src/linux_layout.rs` |
| Starting at login | `app/src-tauri/src/autostart.rs` |
| Settings and where they are stored | `app/src-tauri/src/settings.rs` |
| Finding MCSR Ranked and the names that played on this computer | `app/src-tauri/src/game.rs` |
| Updates | `app/src-tauri/src/update.rs` |
| What changed in each version | `CHANGELOG.md` |

## Building

Requires Node.js 24+ and Rust (stable). On Linux, also the WebKitGTK and tray libraries
(Debian and Ubuntu:
`sudo apt install libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev`).

```bash
cd app
npm install
npm run tauri build
```

## AI assistance

This project is developed with the help of AI coding tools (Claude). All changes are
reviewed and tested by a person.

## License

Copyright (C) 2026 Magma MCSR

The source code is released under the [GNU General Public License v3.0](LICENSE)
(GPL-3.0-only). You are free to read, run and modify it; if you distribute a modified
version, it must also be released under the GPL with its source code.

The Magma MCSR name and logo are not covered by the license. Forks must remove them.
