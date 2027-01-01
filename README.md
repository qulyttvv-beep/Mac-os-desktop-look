# Mac Desktop

A macOS-style desktop shell for Windows 11: a menu bar with a clock on top, a magnifying
auto-hide Dock at the bottom, desktop widgets, Spotlight, Launchpad, a Start menu and live
wallpapers.

## Install

1. Download **`MacDesktop.exe`** from the [latest release](../../releases/latest). It is one
   file of about 6 MB with everything in it, written in Rust: no installer, no folders, nothing else
   to install.
2. Put it where it can stay, for example `Documents\Mac Desktop`: Windows starts it from
   there when you sign in.
3. Run it. It isn't code-signed, so Windows may warn the first time: *More info → Run anyway*.

It needs 64-bit **Windows 11**. Windows 10 (1809 or later) is not tested. No admin rights are needed.

- **Quit:** ✦ logo in the menu bar → **Quit Mac Desktop**. The Windows taskbar comes back.
- **Update:** quit it, replace the file, run it again. Settings stay.
- **Remove:** in *Desktop Settings → Start-up & Lock* switch off **Open at login** and **Your
  wallpaper on the Windows lock screen** (your own picture comes back), quit, then delete the
  exe and the folder `%APPDATA%\Mac Desktop`.

It sends nothing about you anywhere. It goes online only for the weather (Open-Meteo, with the
city you typed in) and opens web searches in your browser.

## The native version (Rust)

### What is new on the native desktop

| Part | What it does |
| --- | --- |
| **Bagley** | The assistant, in the menu bar or with **Win+B**. Type what you want in Croatian or English: open and close apps, arrange windows, volume, brightness, dark mode, music, timers, alarms and reminders, sums and units, the weather, notes, the wallpaper, lock or shut down (he asks first). He is a small model of our own (800 KB, trained by `native/tools`) plus rules, and answers in about a millisecond. What he does not understand goes to the model in LM Studio, only if it is running and has one loaded; otherwise he offers a web search. He speaks when Windows has a voice for the language. The microphone button opens Windows' own voice typing. |
| **Lock screen** | **Ctrl+Win+Q** or *Lock Screen* in the first menu: the wallpaper keeps moving behind the clock, the music, timers and the number of notifications by app (never what they say). Windows Hello asks for the PIN, face or finger; Mac Desktop never sees it. Whenever anything is in doubt (no Hello, a window that cannot be covered, the app crashes) the real Windows lock takes over. It is a curtain over a running session, so for real protection use **Win+L**: that one belongs to Windows and cannot be replaced, but it shows your wallpaper too. Your own lock picture is kept, and comes back when the option is off. |
| **Start-up** | A start screen in the Mac's manner covers the sign-in until the desktop is ready, and the app starts at once instead of after the minute Windows makes start-up apps wait. |
| **AirPods and other buds** | A card with the headphones in 3D appears when their case opens nearby: which generation they are, battery of each bud and the case, how to switch noise cancellation and transparency on them, and a button to connect. Music pauses when you take a bud out; a banner says when they run low. |
| **Batteries** | One list in Control Center for everything connected: AirPods and other headphones, DualSense and DualShock 4 (by cable, or over Bluetooth while Steam or a game uses them), Xbox controllers (four steps), Bluetooth mice and keyboards. Details are in Settings → Devices. Nothing is ever sent to a device. Receivers that keep the level to themselves (many 2.4 GHz mice, the PULSE 3D adapter) are not read. |
| **Brightness and volume** | **Win+F1 / Win+F2** dim the displays for real (DDC/CI or the laptop's panel; with Shift in quarter steps). The volume keys show the Mac's read-out instead of Windows'. |
| **Icons** | Every icon is lit as a solid piece of glass and metal and leans towards the pointer. |
| **Apps** | The Dock does the work of the taskbar: recent files and tasks of an app, dropping files on icons, any order, badges and progress, **Win+1…9**, middle click for a new window, *Open as Administrator*. Icons of background programs live in the menu bar. |
| **Guard** | A second small process brings the taskbar back and starts the app again if it ever crashes or hangs. |

All of it can be switched off in *Desktop Settings*.

### Games on the native desktop

The Dock and menu bar stay out of the way on the game's display. Moving to the bottom
edge cannot open the Dock there. Because the live wallpaper spans the displays, its
animation pauses across them while a game is in front. Other apps keep the usual Dock.

| Action | Control |
| --- | --- |
| Open the Dock in a game | Tap **Win** on its own. This uses the Windows key setting in Desktop Settings. |
| Return to the game | Press **Win** again or **Esc** while the Dock is open. |
| Minimize | Tap **Win**, release it, then press **↓**. You can also click the running game's icon. |
| Restore a minimized game | Click its icon in the Dock or use **Alt+Tab**. |
| Make a windowed game borderless | Right-click its icon in the game Dock and choose **Fill Screen Without Borders**. Use the same command to undo it. |

Mac Desktop leaves the game's display mode and mouse capture alone. **Keep borderless
games up with Dock** allows one restore attempt when opening the Dock for a window you
explicitly made borderless. Ordinary focus changes and minimization never trigger a
restore. An exclusive fullscreen game can minimize or pause when it loses focus.

Build in `native/` with `cargo build --release --locked`. `target/release/MacDesktop.exe` has
everything in it and runs on its own. Run `cargo test --release --locked -- --include-ignored --test-threads=1`
to include the hidden wallpaper test and the read-only fullscreen check.

## The older Electron version (1.0.0)

**`Mac-Desktop-Setup-1.0.0.exe`** is still there in the [1.0.0 release](../../releases/tag/v1.0.0). Run
one version at a time. The sections below describe that version; most of it holds for both.
It installs for your user only and is uninstalled from *Settings → Apps → Installed apps*.

### Build the Electron version

- Run: `npm install`, then `npm start` (quit with `npm run stop`).
- Installer: `npm run dist` → `release\Mac-Desktop-Setup-<version>.exe`.
- Unpacked app only: `npm run package` → `dist\Mac Desktop-win32-x64\Mac Desktop.exe`.

## What's in it

| Part | What it does |
| --- | --- |
| **Multiple monitors** | Works with 2, 3 or more displays automatically: a menu bar on every display (each with its own reserved strip), the Dock follows you to whichever display you push the pointer against the bottom edge of (when hiding is on), widgets can be dragged to and snap on any display, Spotlight/Launchpad/menus open on the display you're using, and the live wallpaper is one seamless picture across all displays. |
| **Menu bar** | On the main display (or on every display, in Desktop Settings). App menu (sleep, restart, lock, About This PC), name of the active app, working File/Edit/View/Window/Help menus (they send the real shortcuts to the app), Finder "Go" menu, Wi-Fi/Ethernet, battery (laptops), Spotlight, Control Center, clock + calendar. Matches the wallpaper's brightness, hides for fullscreen games/videos, and reserves space so maximized windows sit below it; a window dragged or opened under it is moved just below, so its title bar and minimize / maximize / close buttons always stay reachable. |
| **Dock** | When always shown it reserves its strip like the Windows taskbar, so maximized and snapped windows stop above it. Click an app that is in front to minimize all its windows, click again to bring them back. Magnification, slides up when the pointer touches the bottom edge and back down when it leaves, bounce on launch, dots under running apps, running apps appear automatically, window list + Keep in Dock / Quit on right-click, drag to reorder, Downloads + Trash. |
| **Live wallpaper** | WebGL scenes rendered *behind the desktop icons* on every monitor — rendered once and shown on each display (light on the GPU), or optionally as one continuous scene across all of them — finished like a photograph (depth of field, bloom, film grain): **Obsidian** (black liquid in a photo studio, seen in perspective: ripples under your cursor, and drops that fall in, throw up a jet and splash back when you click the desktop or the music hits) and **Gummy Bears** (translucent jelly bears scattered along one long glossy black table that runs across all your monitors — panoramic camera, nobody sitting on a bezel — standing, lying, on their sides, casting coloured shadows; they wobble when you brush them, hop when clicked and bounce to the beat) and **Flux** (generative art: a couple of hundred thousand glowing particles carried by an ever-changing flow field across all monitors; a new random piece melts in every half minute — 13 kinds of flow (currents, galaxies, ribbons, petals, magnetic field lines, circuit traces, starbursts, curtains, glowing shapes, ring bands, an infinity loop, zigzag lightning, pulsing rings), many built around each monitor so every screen has its own centrepiece with streams running between them, in vivid or two-colour palettes where each monitor can wear its own colour; stir it with the pointer, click for a shockwave, the beat fires bursts) and **Warp** (the bridge of a starship at warp: tens of thousands of streaking stars with parallax, the warp-field glow, subspace ripples and nebula gas; every minute or two — or when you click — it drops out of warp beside a planet and then engages again with a stretch, a flash and a shockwave; the main display is the viewscreen and the others are side viewports; the pointer steers). They react to the mouse, to clicks on the desktop and to music playing on the PC (analysed locally, never recorded). A display pauses automatically while a window covers it, and the whole wallpaper stops while a fullscreen game or video is in front. Pick one in *Wallpaper…* (Apple menu, Control Center, Spotlight or the tray) or run `"Mac Desktop.exe" --scene=gummy`. |
| **Liquid Glass** | macOS Tahoe-style glass on the Dock, menus, Control Center, Spotlight and widgets, rendered live on the GPU: the moving wallpaper is refracted in real time along the rounded edges (with a hint of colour dispersion), with a lit specular rim and a highlight that follows the pointer. The menu bar goes transparent. Toggle in *Desktop Settings → Appearance*. |
| **Widgets** | Analog clock, weather (Open-Meteo, location guessed from your time zone), calendar, CPU/RAM/disk monitor, sticky note. Drag them anywhere: they lift while dragging and snap into a grid on release, moving to the nearest free spot instead of overlapping. Right-click for *Arrange Widgets*, *Snap to Grid* and *Style* (Liquid Glass / Classic). They stay on the desktop behind your windows. |
| **Start menu** | Press the **Windows key** (or pick *Start Menu* in the Apple menu, Spotlight or the tray): a search box that finds apps, Windows settings pages, recent files and the web as you type (arrow keys + Enter), pinned apps (drag to reorder, scroll for more pages), *Recommended* — the files you opened recently (can be hidden in Desktop Settings) — and *All apps* A–Z with a letter index. Your account, Documents / Downloads / Pictures, Settings and a power menu (Lock, Sleep, Sign out, Restart, Shut down) sit along the bottom. Right-click an app to pin it, move it to the front or add it to the Dock. Win+shortcuts (Win+E, Win+L…) keep working. Can be turned off in Desktop Settings. |
| **Spotlight** | `Alt+Space`: apps, settings pages, folders, power actions, a calculator (`12*(3+4)`) and web search. |
| **Launchpad** | Full-screen app grid with pages and search. Right-click an app to add it to the Dock. |
| **Control Center** | Network, real Bluetooth on/off, Dark Mode, brightness for monitors that support DDC/CI, volume with output-device switching, per-app volume mixer, microphone level and input switching (when a mic is present), Now Playing with title/artist/album art and real play/pause/skip, plus quick toggles for Dock hiding, the Windows taskbar, widgets and the live wallpaper. |

## The Windows taskbar

By default Mac Desktop hides the Windows taskbar so the Dock replaces it. It is put back
exactly as it was when you quit (menu → *Quit Mac Desktop*, the tray icon, or `npm run stop`).
Toggle it in Control Center or Desktop Settings.

If the app is ever force-killed while the taskbar is hidden, just start Mac Desktop again and quit
it, or restart Windows Explorer from Task Manager.

## Files

```
src/main/      main process: windows, settings, Win32 bindings (koffi), app index, system info
src/helper/    PowerShell helper: volume, 256px app icons, Start-menu app list, Windows-key hook,
               music levels for the wallpaper (WASAPI loopback)
src/renderer/  menubar, popup (menus/Control Center/settings), dock, widgets, spotlight, launchpad,
               start (Start menu), wallpaper (WebGL scenes)
scripts/       dev launcher and icon generator
```

Settings live in `%APPDATA%\Mac Desktop\settings.json`.

## Credits

The typeface is [Inter](https://rsms.me/inter/) (SIL Open Font License 1.1). The native version uses the
Rust crates `windows`, `serde` and `serde_json` (MIT or Apache-2.0). Mac Desktop is a hobby project and
has nothing to do with Apple or Microsoft.
