<p align="center">
  <img src="apps/sas-launcher/assets/logo.png" alt="SAS" width="220" />
</p>

<h1 align="center">SAS CNF LARP LAUNCHER</h1>

<p align="center">
  A fork of <a href="https://github.com/iceboerg00/larp-amd">larp-amd</a> that adds
  <b>PC-style keyboard &amp; mouse play</b>, a <b>full launcher</b> for every option of the package and
  the game, and the <b>Menyoo trainer</b>. One ready-to-run zip: unpack, open
  <code>sas-launcher.exe</code>, play.
</p>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Download the latest release</b></a> ·
  <a href="#installation">Install</a> ·
  <a href="#whats-new">What's new</a> ·
  <a href="#controls">Controls</a> ·
  <a href="#building-from-source">Build from source</a> ·
  <a href="#türkçe">Türkçe</a>
</p>

> **Legal notice:** This repository and its releases contain **no game files, proprietary code,
> encryption keys, game assets or DRM circumvention tools**. You need your own lawfully obtained
> copy of the game. This is an independent, non-commercial project. It is not affiliated with,
> endorsed by or sponsored by any console maker, game developer or publisher. All trademarks
> belong to their owners.

<p align="center">
  <img src=".github/assets/sas/play.png" alt="SAS Launcher: the PLAY tab" width="860" />
</p>

---

## Contents

- [Requirements](#requirements)
- [Installation](#installation)
- [What's new](#whats-new)
  - [Keyboard & mouse](#keyboard--mouse)
  - [Your keys in the game's own prompts](#your-keys-in-the-games-own-prompts)
  - [SAS Launcher](#sas-launcher)
  - [YouTube, TikTok and the web on the phone](#youtube-tiktok-and-the-web-on-the-phone)
  - [Menyoo trainer and teleport](#menyoo-trainer-and-teleport)
  - [Other changes](#other-changes)
- [Controls](#controls)
- [Building from source](#building-from-source)
- [Troubleshooting](#troubleshooting)
- [Credits](#credits) · [License](#license)
- [Türkçe](#türkçe)

---

## Requirements

- Nothing else to download: the release zip is the whole larp-amd 4.6 package with the fixes of 4.6.1
  with everything of this fork in it.
- Your own copy of the game: the Xbox Series build, with `game_scarlett_master.exe` and its data
  files.
- Windows 10 or 11 (x64) and a Direct3D 12 GPU as larp-amd needs. larp-amd's main target is
  AMD Radeon (RDNA 2, 3 and 4).
- A keyboard and mouse. A controller still works.

## Installation

1. Download **`SAS-CNF-LARP-LAUNCHER-1.6.zip`** from the [Releases page](../../releases/latest).
2. Unpack it anywhere, in a folder of its own (not inside `Program Files`).
3. Start **`sas-launcher.exe`**.
4. First start only: press **SET GAME FOLDER** and pick the game's folder (the one with
   `game_scarlett_master.exe`).
5. Press **LAUNCH** (or Enter). The first start translates the shaders; a counter at the top of
   the window shows it (on AMD 20 to 30 minutes, once). The keys and the mouse work once it is
   done.

**NVIDIA cards:** set the shader heap once, from PowerShell started as administrator:

```powershell
& "C:\path\to\SAS-CNF-LARP-LAUNCHER-1.6\bin\larp.exe" nv-profile --mb 2048
```

(`--mb 1024` for 8 GB cards.) `series-x.cmd` and `series-s.cmd` still start the game without the
launcher; larp's own notes are in `README-larp.txt` in the zip.

The launcher saves every change at once. The game reads `options.ini` and `settings.ini` at its
next start. Key changes reach a running game within a second.

**Updating:** one click in the launcher's **UPDATES** tab, with the game closed. It downloads the
new version, installs it and starts the launcher again. Saves, settings, keys and shaders stay.
The replaced files are kept in `update\previous`. The first start after an update can translate
the shaders again.

**From 1.3 or older, once by hand** (those versions cannot update themselves): unpack the new zip
into a new folder and move `data\` (saves, settings), `cache\` and `game-dir.txt` over. From 1.2
or 1.3, move `options.ini` too.

**Uninstalling:** delete the folder.

---

## What's new

Everything below is on top of larp-amd. All of larp-amd's own features are kept.

### Keyboard & mouse

A complete PC control layer, built on the game's own controller layout so that every action of
the game keeps working. It is the default; *Settings → Keyboard, mouse & mods → Keyboard & mouse
support* switches between **SAS (recommended)**, **Darner** (the package's other layer, keys from
`bindings.ini`) and **Off** (a controller only).

- **A key table for each situation:** on foot, cars, motorcycles, bicycles, aircraft
  (helicopters and planes), construction and utility vehicles, boats, and menus with tabs. The
  table is picked automatically from what the game itself reports (its live input actions and
  the vehicle's class).
- **Every key can be changed** in the launcher's **CONTROLS** tab: up to three keys or mouse
  buttons for each action, saved in `%LOCALAPPDATA%\sas\controls.ini`.
- **Direct mouse camera:** the mouse turns the game's camera itself, with no stick dead zone,
  acceleration curve or snapping back. It works the same in every vehicle, also in construction
  machines and boats.
- **Separate sensitivities** for looking, aiming, sniper scopes, vehicles and minigames. `[` and
  `]` change the camera sensitivity in game.
- **Vehicles:**
  - W / S drive, A / D steer, Space is the handbrake.
  - Alt / Ctrl lean: wheelies on motorcycles, an excavator's arm.
  - Shift is the horn, H the headlights.
  - The left mouse button shoots the vehicle's weapons; hold **Tab** and use the mouse buttons to
    step through them.
- **Bicycles:** Shift pedals, Space jumps, H rings the bell.
- **Aircraft:** W / S throttle, A / D and the number pad steer, Space fires. Hold the mouse
  flight key (the left mouse button by default) and the mouse flies the aircraft.
- **Radio:** the left arrow opens it, Q / E change the station, and up / down move between its
  tabs.
- **Weapon wheel** (hold Tab): E switches between Weapons and Items, Q uses adrenaline on foot,
  and the mouse picks.
- **Hotwiring, the slim jim and the key cloner:** push the mouse the way the stick should point
  and leave it there; the stick stays until the ring is full. I, J, K and L push it too.
- **Map:** the mouse pans and the wheel zooms. **Pause menu** and **shops with tabs** (the tattoo
  shop): Q / E step through the tabs.
- **Special ability:** **Caps Lock** (the controller's L3 + R3). Shift + C works too.
- **Walking:** N switches walking on and off; Right Alt walks while held.
- **F2** locks or frees the mouse cursor.

### Your keys in the game's own prompts

The game's button prompts show **your keyboard keys and mouse buttons** instead of controller
buttons: in the HUD, the phone, menus with tabs, shops, the radio and the weapon wheel. Change a
key in the CONTROLS tab and the prompt changes with it (after the next start of the game).

### SAS Launcher

One window for the whole package. The changes are saved at once.

<p align="center">
  <img src=".github/assets/sas/settings-graphics.png" alt="Settings: Graphics" width="49%" />
  <img src=".github/assets/sas/controls.png" alt="Controls: on foot" width="49%" />
</p>

- **PLAY:** shows the console (Xbox Series X or S, a click to switch), display, upscaling and
  keyboard & mouse at a glance. Then **LAUNCH**.
- **SETTINGS**, in seven pages. Each option says what it does, and each page has a
  **RESET SETTINGS** button that puts it back to the launcher's defaults.
  - **Display:** resolution, borderless fullscreen, frame-rate cap and language.
  - **Upscaling & frames:** the upscaler, frame generation and their versions.
  - **Graphics** and **Graphics (advanced):** every picture option of the in-game F10 menu, so the
    game can be set up before it starts.
  - **Performance:** memory, streaming and the shader compile options.
  - **AMD fixes & debug:** larp-amd's AMD workarounds and diagnostics.
  - **Keyboard, mouse & mods:** the keyboard & mouse layer, Menyoo on / off, and folder shortcuts.
- **CONTROLS:** the key tables for every situation, the mouse page (sensitivities, invert, mouse
  flight) and a list of all the extra keys.
- **UPDATES:** the button that updates the package with one click, and what each version changed.
  A red dot on the tab means a new version is out. At its start the launcher asks GitHub for the
  list of releases and sends nothing about you or your PC; the tab has a switch to turn that off.

<p align="center">
  <img src=".github/assets/sas/settings-kbm.png" alt="Settings: Keyboard, mouse & mods" width="70%" />
</p>

### YouTube, TikTok and the web on the phone

The in-game phone's home screen has more apps: **YouTube**, **TikTok** and **DuckDuckGo**, as live
web pages on the phone's own screen, with sound. (The **SAS** tile opens nothing yet.)

| | Mouse & keyboard | Controller |
|---|---|---|
| Cursor | Mouse | Left stick |
| Click | Left mouse button | A |
| Scroll; next / previous video in Shorts and TikTok | Mouse wheel | Right stick |
| Back | Right mouse button, Ctrl or Backspace | B |
| Search / play and pause | | X / Y |
| Close the app | Esc | |

They need Microsoft Edge WebView2, which comes with Windows 10 and 11. Their browser data is in
`%LOCALAPPDATA%\SAS-larp`. *Settings → Keyboard, mouse & mods → Phone web apps* switches them off.

### Menyoo trainer and teleport

- **[Menyoo DX12](https://github.com/joeplenty/menyoo-dx12) 3.1.2** by joeplenty is bundled,
  unmodified. Press **F7** in game for the player, vehicles, world, weapons and teleport menus.
  The launcher switches it on and off.
- **F6** teleports you to the map waypoint.

### Other changes

- **The weather changes by itself again.** Weather forced by a mission or a script used to stay
  for good; it is let go now and the game's own schedule goes on. Weather you lock yourself with
  Menyoo stays.
- **Sniper scopes** open on what was in the middle of the screen.
- **Ultrawide:** the game draws a real 21:9 or 32:9 picture with the interface over its whole width,
  instead of a 16:9 one with black bars. Pick your monitor's size in *Settings → Display → Output
  resolution* (2560x1080, 3440x1440, 3840x1600 or 5120x1440), with borderless fullscreen on.
- **V** switches the first-person view.
- **FSR frame generation** is shown and paced by AMD's own swap chain, as in larp-amd 4.6. larp's own
  pacing, which has less input lag, can be chosen instead (*Settings → Upscaling & frames → FSR frame generation pacing*).
  Intel XeSS frame generation is there too (*Generated by*), off by default.
- **No ghosting in fast turns:** when the mouse turned fast, the game told upscalers and frame
  generation a much smaller turn than the real one, and the character or the car was drawn twice.
  They get the real one now, on every card.
- **FSR 3.1 and FSR 4 frame generation** are switched in the F10 menu while you play.
- **Fewer stutters:** streaming and memory tracking cost less, and game saves are written in the
  background. A **Quality preset** (*Settings → Performance*) trades a little detail for more fps.
- **Straight to the screen:** a picture larger than the screen (4K on a 1440p one) skips the
  Windows desktop, for less input lag (*Settings → Display*).
- **AMD Anti-Lag 2** is off by default (*Settings → Upscaling & frames*). With frame generation it
  works only through AMD's swap chain, and pauses otherwise.
- The **F9** performance panel shows frame generation's own frame rate in its headline, and how
  long you have been playing.

---

## Controls

The default keys. Any of them can be changed in **Launcher → CONTROLS**.

| Key | On foot | In a vehicle |
|---|---|---|
| W A S D | Move | W gas, S brake / reverse, A D steer |
| Mouse | Look | Look |
| Left mouse / F | Shoot / attack (F: grab) | Shoot (weapons on board) |
| Right mouse | Aim | Aim |
| Space / Enter | Jump / climb | Handbrake (bicycle: jump) |
| Left Shift | Sprint | Horn (bicycle: pedal) |
| Caps Lock | Special ability | Special ability |
| Left Ctrl / Backspace | Crouch (Backspace: back in the phone and menus) | Ctrl: lean back |
| Left Alt | | Lean forward |
| E | Interact / enter vehicle | Exit vehicle |
| R / X | Reload / melee | |
| Q | Take cover | Shoot |
| H | | Headlights (bicycle: bell) |
| Tab (hold) | Weapon wheel (E: Weapons / Items, Q: adrenaline) | Weapons (the mouse buttons step) |
| T / Up | Phone | Phone |
| Z / Down | Objective / minimap | Objective / minimap |
| Left arrow | Weapon wheel left | Radio (Q / E station, up / down tabs) |
| Right arrow | Partner menu / talk | |
| C / middle mouse | Look behind / camera | Look behind / camera |
| M | Map (the mouse pans, the wheel zooms) | Map |
| Esc / P | Pause menu (Q / E tabs) | Pause menu |
| N / Right Alt | Walk (switch / hold) | |
| V | First-person view | First-person view |

| Key | Anywhere |
|---|---|
| F2 | Lock / free the mouse cursor |
| F6 | Teleport to the map waypoint |
| F7 | Menyoo trainer |
| F9 | Performance panel (fps, frame generation, time played, video memory) |
| F10 | Layer menu: resolution, upscaler, frame generation, graphics |
| `[` / `]` | Camera sensitivity down / up |
| Alt + Enter | Borderless fullscreen on / off |

---

## Building from source

The same toolchain as larp-amd (the version pinned in `rust-toolchain.toml`, MSVC):

```powershell
git clone https://github.com/SASKOMANDO/SAS-CNF-LARP-LAUNCHER.git
cd SAS-CNF-LARP-LAUNCHER
cargo build --release -p larp -p sas-launcher
```

Copy `target\release\larp.exe` into the package's `bin\` folder, and
`target\release\sas-launcher.exe` into the package's folder. Everything else is as larp-amd
describes it: see [LARP-AMD-README.md](LARP-AMD-README.md) and the [docs](docs/).

## Troubleshooting

- **The game does not start, or larp-amd errors:** see larp-amd's
  [troubleshooting guide](docs/troubleshooting-and-crashes.md). The exit codes are the same.
- **Something looks wrong after changing settings:** press **RESET SETTINGS** on that page.
- **F9 says "XeSS (needs FSR/DLSS)":** set *Upscaler* to **Automatic**, **AMD FSR** or **NVIDIA DLSS**.
  "XeSS (waiting)" in menus and loading screens is normal.
- **Keys feel wrong:** *CONTROLS* → **RESET THIS TABLE**, or delete
  `%LOCALAPPDATA%\sas\controls.ini`.
- **Back to the package's own keyboard layer:** *Settings → Keyboard, mouse & mods* → **Darner**.
- **Logs** are in the package's `logs\` folder (*OPEN LOGS FOLDER* in the launcher).

---

## Credits

- **SAS** and **[Claude](https://claude.com/claude-code)** (Anthropic): this fork was built
  together with Claude Code. That covers the keyboard & mouse layer, the key caps, the launcher
  and the rest of the changes listed above.
- **[larp-amd](https://github.com/iceboerg00/larp-amd)** by iceboerg00 and its contributors, and
  everyone it credits: **[VIctory](https://github.com/Marvisak/VIctory)** (Marvisak and
  contributors), **[Darner](https://github.com/tyr0nsur/Darner)**, **[XCL](https://github.com/ivall/xcl)**
  and the community forks named in [LARP-AMD-README.md](LARP-AMD-README.md). The full history of
  the base project is kept in this repository.
- **[Menyoo DX12](https://github.com/joeplenty/menyoo-dx12)** by joeplenty (MIT), bundled
  unmodified in the release.
- **zeex64** and **SovietBearz0r** of VIctory (GPL-3.0): the phone's web apps are built on their
  in-game YouTube.
- **[larp-weather-fix](https://github.com/sov87/larp-weather-fix)** by sov87 (GPL-3.0-or-later):
  the weather that moves on by itself again.
- **[thanos-larp](https://github.com/LovelyCrybaby/thanos-larp)** (GPL-3.0): some of the performance code.
- **[larpcity](https://github.com/larpcity/larp)** and its contributors (GPL-3.0): most of the performance code
  of 1.6 (ambrosia-works, ExzoTikStyle, Logan, eyyun, Doffi4, biega-dev, Bud-Open, xstraok, chris, haroldrc,
  Zeref, bobjoe400).
- **[SousaTrashBin's larp](https://github.com/SousaTrashBin/larp)** (GPL-3.0): the AMD build that brought these
  together and showed the way; the waking of job workers comes from **Gimzzy's LARP** by way of it.
- **Z-ROX** (GPL-3.0-or-later): its runtime is vendored in `crates/zrox-rt` and
  `crates/zrox-layout` (see their `NOTICE` files).
- **Portheon** (GPL-3.0-or-later): the keyboard key caps in the game's prompts.
- **Vertex kit:** the reference for the game's input action names and the PC key layout.

## License

**GPL-3.0-or-later**, as larp-amd and VIctory. See [LICENSE](LICENSE). The complete source of
every release is in this repository. Menyoo DX12 stays under its own MIT licence
(`licenses\` in the release zip).

---

## Türkçe

**SAS CNF LARP LAUNCHER**, larp-amd 4.6.1'in üzerine kurulu, hazır bir paket. Başka bir şey
indirmene gerek yok. İçinde şunlar var:

- **SAS klavye-mouse desteği:**
  - Yaya, araba, motor, bisiklet, uçak, iş makinesi, tekne ve menüler için ayrı tuş tabloları.
  - Oyunun kamerasını doğrudan çeviren mouse.
  - Nişan ve dürbün hassasiyeti.
  - Oyundaki tuş ipuçlarında senin tuşların görünür.
  - Özel yetenek Caps Lock'ta.
- **SAS Launcher:**
  - Paketin ve oyunun bütün ayarları tek pencerede; F10'daki bütün grafik ayarları da var.
  - Her sayfada RESET SETTINGS.
  - Tuş tabloları ve hassasiyetler CONTROLS sekmesinde.
- **Telefonda YouTube, TikTok ve DuckDuckGo:** mouse tekeriyle kaydırılır; sağ tık, Ctrl veya
  Backspace geri gider, Esc uygulamayı kapatır.
- **Menyoo trainer** (F7) ve haritadaki işarete ışınlanma (F6).
- **Ultrawide:** 21:9 ve 32:9 ekranda siyah bant yerine geniş görüntü. Monitörünün boyutunu
  *Settings → Display → Output resolution*'dan seç (2560x1080, 3440x1440, 3840x1600 veya 5120x1440).
- **Kendi kendine değişen hava:** görevlerden sonra takılı kalan hava bırakılır.
- **Tek tıkla güncelleme:** launcher'daki **UPDATES** sekmesi yeni sürümü indirir, kurar ve launcher'ı
  yeni sürümde tekrar açar. Kayıtlar, ayarlar, tuşlar ve shader'lar kalır. Bütün sürümlerin notları da orada.

**Kurulum**

1. [Releases](../../releases/latest) sayfasından **`SAS-CNF-LARP-LAUNCHER-1.6.zip`** dosyasını indir.
2. Zip'i kendi klasörüne aç (`Program Files`'ın içine değil).
3. **`sas-launcher.exe`**'yi çalıştır. İlk açılışta **SET GAME FOLDER** ile oyunun klasörünü
   (`game_scarlett_master.exe`'nin olduğu yer) seç.
4. **LAUNCH**'a bas. İlk açılışta shader'lar hazırlanır (AMD'de bir kereye mahsus 20-30 dakika).

**NVIDIA kart:** yönetici PowerShell'de bir kez `bin\larp.exe nv-profile --mb 2048` çalıştır
(8 GB kartlarda `--mb 1024`).

**Güncelleme:** oyun kapalıyken **UPDATES** sekmesindeki düğmeye bas, gerisini launcher yapar.
1.3 ve öncesi kendini güncelleyemez. O sürümlerden bir kez elle geç: yeni zip'i yeni bir klasöre aç,
`data\`, `cache\` ve `game-dir.txt`'yi taşı (1.2 ve 1.3'ten `options.ini`'yi de).

Oyun dosyaları bu projede yok; oyunun kendi yasal kopyası gerekir.

<p align="center"><b>SAS</b></p>
