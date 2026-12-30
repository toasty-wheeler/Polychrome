# Polychrome - an RGB Fan speed hub

Open-source RGB lighting and fan control for Windows, written in Rust. Plug a
device in and it shows up; give each device (or each key) its own effect, and
games with Razer Chroma support light **every** device, not only Razer ones.

![The Devices tab: every device on one grid with live colours](docs/screenshots/devices-keyboard.png)

## Why this exists

A typical gaming PC has lighting from four or five brands, and each brand
wants its own app running in the background: Razer Synapse for the keyboard,
Armoury Crate for the motherboard, NZXT CAM for the cooler, another tool for
the mouse, another for the fans, another for the monitor strip. They are
heavy, they phone home, they fight over the same devices, and Razer Chroma
game lighting only reaches hardware Razer has a deal with.

Polychrome is one small native program that does the job of all of them:

| Replaces | For |
|---|---|
| **Razer Synapse / Razer Chroma app** | Razer keyboard, mouse and mousepad lighting, and the Chroma SDK games talk to |
| **Razer Chroma Connect** | sending game lighting to non-Razer devices |
| **Logitech G HUB** | LightSync game lighting, including games that only accept Logitech's signed DLL |
| **ASUS Armoury Crate / Aura Sync** | motherboard LEDs and ARGB headers |
| **NZXT CAM** | Kraken pump lighting (lighting only) |
| **GIGABYTE RGB Fusion / AORUS Engine** | graphics card lighting and the AORUS LCD Edge View screen |
| **SignalRGB / iCUE**-style suites | one canvas with every device, effects that flow across all of them |
| **Fan Control** | temperature-driven fan curves (it can import your Fan Control curves) |
| **Skydimo** | monitor ambilight strips that follow the screen |
| **hmlab.tech / HubScreen** | the HM Hub Pro USB hub's screen |

It is MIT licensed, has no account, no telemetry and no updater, and idles
at a few percent of one CPU core from the tray.

## Features

### One grid for everything

Every device sits on one grid with its live colours. Drag devices to match
your desk, rotate them, and click one for its settings. Positions matter:
*Wave* flows across the whole layout, and game lighting is mapped by where
each LED sits.

Double-click a device (or *Select LEDs*) to pick individual keys or LEDs
(click, Ctrl-click or drag a box). Effects then apply only to them, and you can
drag them into place. Undo and redo cover every change.

ARGB headers (motherboard and hub) can't report what is plugged into them, so
each header has a searchable list of about 220 fans, AIO pumps, strips, cable
extensions and cases with their LED counts: pick yours and how many are
chained, and the header gets the right LED count and is drawn as fan rings
or a strip. You can still set the LEDs by hand.

![Selecting LEDs on the motherboard](docs/screenshots/layout-edit.png)

### Background and wallpaper

Turn on the *Background effect* (overview panel, or *Edit* on it) and one
effect plays in a box behind the devices. Drag a device over it and each of
its LEDs takes the colour under it; drag it off and it plays its own effect
again. Move the box and resize it by its corner, or lock it in place (the
padlock on its tab) so it stays put while you drag devices over it. Games
still take over devices that follow them.

*Wallpaper as an RGB device* turns your desktop wallpaper into a grid of
lights (16:9, 21:9, 32:9 and more, from 8 × 6 up to 256 × 72) that sits on
the grid like any device: put it over the background, or give it its own
effect. Polychrome streams the grid to
[RGB Wallpaper](https://github.com/qiangqiang101/RGB-Wallpaper/releases),
which runs as the wallpaper in Wallpaper Engine or Lively Wallpaper and draws
the lights (shape, gap, blur, a cover image, and an idle effect for when
Polychrome is closed). It speaks the same UDP format as the
[OpenRGB Wallpaper Engine](https://github.com/qiangqiang101/OpenRGB-Wallpaper-Engine)
plugin, so no OpenRGB plugin is needed.

### Effects

Static, Breathing, Spectrum, Wave, Wheel, Tidal, Ripple, Reactive (on key
presses), Starlight, Fire, Visor, Lightning, Plasma, Audio meter (whatever is
playing), Ambient (the screen's colours) and Temperature (a colour scale
driven by any sensor). Each has its own colours and speed, and saved
palettes are shared across devices.

### Game lighting (Razer Chroma SDK)

Games that support Razer Chroma send their lighting to Polychrome, which maps
it onto every device you allow, keyboard layouts included.

![The Games tab](docs/screenshots/games.png)

* **REST API** (`http://localhost:54235/razer/chromasdk`): games, mods and
  web pages that use it work with no setup. Razer's Chroma SDK service uses
  that port while it runs; quit Synapse and stop the *Razer Chroma SDK
  Service* and *Razer Chroma SDK Server* services to let Polychrome take it
  over.
* **Make games see Chroma** (Games tab, needs admin once): installs the
  bridge DLLs into System32 / SysWOW64 and creates the *Razer Chroma SDK*
  registry entry if missing, so games offer their Chroma option without
  Razer's software. A Razer DLL that is replaced is backed up to
  `%ProgramData%\Polychrome\razer-backup` and restored on *Remove*.
* **Per game**: Polychrome ships a drop-in `RzChromaSDK64.dll` /
  `RzChromaSDK.dll` bridge (Games tab, *Add a game...*) that forwards to
  Polychrome over `127.0.0.1:54236`. Games that verify Razer's signature on
  the DLL refuse it; those need the REST API or Razer's software.

### Other games and apps

The same bridge DLL also speaks the other vendors' game lighting SDKs, so
their games light your devices too:

* **Logitech LightSync** (LED SDK) and **Alienware AlienFX** (LightFX)
  games: *Install for LightSync and LightFX games* on the Games tab (admin
  once) puts `LightFX.dll` in System32 / SysWOW64 and points Logitech's LED
  SDK registry entry at Polychrome. Whatever was there before (G HUB, an
  Alienware DLL) is backed up and put back on *Remove*.
* **LightSync games that check signatures or run anti-cheat** (GTA V):
  these only load Logitech's own signed DLL, which talks to G HUB over
  `127.0.0.1:9010`. Polychrome answers on that port in G HUB's place, so the
  game keeps its genuine Logitech DLL and the lighting still lands on your
  devices. If G HUB was installed once, Polychrome keeps a copy of that DLL
  (it is never shipped with Polychrome); G HUB itself can then be removed.
  Tested with GTA V Enhanced, Killing Floor 2 and Dying Light.
* **OpenRGB apps**: Polychrome answers the OpenRGB SDK on `127.0.0.1:6742`,
  OpenRGB's usual port, as six devices (keyboard, mouse, mousepad, headset,
  keypad, Chroma Link). Anything written for OpenRGB can drive it, such as
  Assetto Corsa's Custom Shaders Patch *RGB Control* app, OpenRGB.NET and
  openrgb-python scripts. The bundled OpenRGB moves to port 6743.
* **Corsair iCUE** games: games on CUE SDK 2/3 work automatically.
  Polychrome answers on the named pipes iCUE uses, so the game's own
  `CUESDK*.dll` sends its lighting here and nothing is installed in the game
  (while iCUE itself is running it keeps them, so quit iCUE). Games on the
  newer iCUE SDK 4 need *Add an iCUE game...*, which replaces the
  `iCUESDK*.dll` the game ships with the bridge, keeping the original beside it
  (this also works for an SDK 2/3 game that doesn't connect on its own).
* **OBS Studio**: works through a script you add in OBS once (Tools ›
  Scripts › +, the file is `obs\polychrome-obs.lua`; it uses OBS's built-in
  Lua). While you record, the logo or Scroll Lock light of your keyboards
  pulses red, amber when paused, purple while streaming. Polychrome says so
  when it sees OBS running without the script.

Per-key data goes to keyboards, whole-device colours to the rest. Flash and
pulse effects show their colour without the animation. Integrations that need
a mod or plug-in installed into the game (Rocket League's BakkesMod, for
example) aren't included.

The app that changed its lighting most recently wins, as with Razer's
software. Per device you choose whether games control it, mirror the game's
keyboard lighting onto it, or never touch it. **New virtual device** (next to
New curve on the Devices page) adds devices you don't own, to test what games
and effects send: the Chroma peripheral types games address, and every device
Polychrome supports, in 18 categories with a search. Razer, Skydimo, ASUS Aura,
NZXT and RGB Fusion devices get their real layouts; OpenRGB's devices get a
generic layout of their kind, since OpenRGB reads the real one from the device.
Virtual screens show up in Settings › Screens.

### Fans and temperatures

Temperatures and fans appear on the grid next to their devices. Make a curve
(Linear, Graph, Fixed, or a Mix of other curves), pick its sensor, and drag
its dot onto any number of fans. Each fan shows its target and its actual
speed. Fans without a curve stay under BIOS control, and fan control stays off
until you switch it on. Curves can be imported from
[Fan Control](https://github.com/Rem0o/FanControl.Releases).

Readings come from Polychrome's own sensor helper. If it stops answering for
15 seconds (60 while it first starts), Polychrome falls back to a running
[OpenHardwareMonitor](https://openhardwaremonitor.org) or LibreHardwareMonitor
app (through their WMI data) until the helper is back. The fallback only reads
values; fan control pauses meanwhile.

![Fan curves wired to fans](docs/screenshots/curve-card.png)

![A fan card: target in the middle, measured speed below](docs/screenshots/fan-spin.png)

### Ambilight strips (Skydimo)

Skydimo monitor strips, light bars and LED strips are found automatically
(serial CH340 and HID models). Pick the monitor's model, or for a generic
strip set the shape (one strip, sides, or a 3- or 4-sided frame) and the LED
count of each run. *Ambient* then follows what's on the screen: the whole
picture, its average colour, or each LED taking the screen edge nearest to
it. Every other effect works on the strip too. New virtual device has a virtual strip for trying it out without one.

![An ambilight strip around a monitor](docs/screenshots/ambilight.png)

### Screens

Screens show up on the grid as a live preview of what they display.

* **AORUS LCD Edge View**: upload an image or GIF (or drop one on the
  panel), choose how it fits, switch between the built-in animations and your
  picture, and choose which live readings (temperature, clocks, usage,
  power...) cycle over it. The panel keeps the picture after power-off.
* **HM Hub Pro**: an album of images and GIFs, brightness, rotation,
  slideshow timing, and graphs of the bus voltage and per-port current.

![The AORUS LCD Edge View panel](docs/screenshots/screen-lcd.png)

### Settings

Close to tray, start with Windows, master brightness, fan and sensor access,
screens, Wi-Fi lights, and the bundled OpenRGB.

![Settings](docs/screenshots/settings.png)

## Supported devices

Polychrome drives the devices below itself, and hundreds more through the
bundled OpenRGB (a development build, master 86938c5: OpenRGB 1.1 plus about
60 newer devices such as RTX 50 cards and HYTE's CNVS, NP50 and THICC Q60).
**To check whether your device works, look it up in
[OpenRGB's supported devices list](https://openrgb.org/devices_1.1.html)**
(filter by type: graphics cards, motherboards, RAM, mice, keyboards, coolers,
LED strips and more). Anything marked supported there shows up in Polychrome.

| Device | How | Status |
|---|---|---|
| Razer Huntsman Mini | Razer HID protocol, per key | Tested |
| Other Razer keyboards / mice / mousepads | Razer HID protocol (OpenRazer data) | Untested |
| Razer zone-lit models (Cobra, DeathAdder Essential, Viper 8kHz, Cynosa Lite, Tartarus Chroma, older Blades…) and Kraken 7.1 Chroma / V2 / TE / Ultimate / Kitty V2 headsets | OpenRazer data: static colour per zone; headset memory protocol | Untested |
| Razer models OpenRazer doesn't support (Kraken V3/V4, Leviathan V2, Seiren Emote, Naga Pro V3, BlackWidow V4 Pro 75%…) | Bundled OpenRGB | Untested |
| ASUS Aura USB motherboards (onboard LEDs + ARGB headers) | Aura USB direct mode | Tested (AULA3-6K75) |
| NZXT Kraken X42/X52/X62/X72 | Kraken2 HID, logo + 8-LED ring | Tested (fw 6.0.2) |
| Gravastar mice (2.4 GHz dongle) | Compx config protocol | Tested |
| GIGABYTE AORUS RTX 30 graphics cards | RGB Fusion over NVIDIA I2C | Tested (RTX 3070 Ti Master) |
| GIGABYTE AORUS LCD Edge View (graphics card screen) | NVIDIA I2C, address 0x61 | Tested (RTX 3070 Ti Master, F2.0) |
| HM Hub Pro (USB hub with a screen, C019:0401) | CDC serial | Tested (fw 1.3.7) |
| Keyboard drawing | OpenRGB keyboards placed by key name at real ANSI/ISO positions and widths; macro, media, logo and light-bar LEDs laid out around the board. Razer boards with extra rows (BlackWidow V4 / V4 Pro, Huntsman Elite, Huntsman V2 Analog) show their macro keys, media keys and underglow | — |
| Keyboard layouts (62 models) | From Project Aurora (MIT): Wooting One / Two, Ducky One 2 RGB TKL / Shine 7, Corsair K65 / K68 / K70 / K95 / K100 / Strafe, Logitech G213 / G410 / G513 / G810 / G815 / G910 / G915 / G PRO, SteelSeries Apex M750 / M800, Cooler Master MasterKeys / SK650, HyperX Alloy Elite RGB, ROCCAT Ryos / Vulcan TKL, ASUS ROG Strix Flare / Scope, Keychron Q1, Drevo BladeMaster, Sound BlasterX K08, HP OMEN, laptops and generic boards. An OpenRGB keyboard whose name matches gets the model's exact key places and extra keys, and every key is tied to its key in game lighting; all of them are also virtual devices | — |
| Mice, mousepads, headsets (New virtual device) | 30 layouts from Project Aurora (MIT): Logitech G502 / G900 / G102, Corsair M65 / Sabre / Katar, SteelSeries Rival 300 / QcK Prism, HP OMEN, Bloody, ROCCAT, plus Aurora's generic mouse, mousepad and 1-5 LED headset layouts | — |
| Alienware AW3821DW, AW3423DW / AW3420DW and other pre-"F" Alienware monitors (187C:10xx) | AlienFX v6 HID, 4 zones | Untested (protocol from the AlienFX SDK and alienfx-tools) |
| LG UltraGear 38GL950G (Sphere Lighting) | LG monitor HID, 48-LED ring, direct mode | Untested (same protocol as the 27GN950) |
| ASUS ROG Swift PG43UQ | Feature reports, logo light | Untested |
| Skydimo ambilight strips, light bars and LED strips | Adalight-style serial (CH340) or HID | Untested (written from Skydimo's controller plugins) |
| Logitech G19 / G19s keyboard screen (C229) | 320×240 frames over USB; needs WinUSB on the keyboard's "Interface 0" (Zadig, once) | Untested (protocol from G19USB) |
| Lian Li Galahad II LCD / Vision, HydroShift LCD, Uni Fan TL LCD | HID, JPEG frames | Untested (protocol from lian-li-linux) |
| Lian Li Universal Screen 8.8", Lancool 207 Digital (case screen), HydroShift II LCD Circle / Square (cooler screens) | USB, JPEG frames; switched out of monitor mode only when you turn it on. HydroShift II pump and fans are left to the cooler | Untested (protocol from lian-li-linux) |
| Turzx / Turing smart screens and UsbMonitor 3.5", 5", 7" (revision A, 1A86:5722) | USB serial | Untested (protocol from turing-smart-screen-python) |
| Thermalright Vision coolers and screens (87AD:70DB) | USB, JPEG or 16-bit frames; the screen reports its size | Untested (protocol from thermalright-lcd-control) |
| NZXT Kraken Z, Kraken 2023 / Elite, 2024 Elite / Plus screens | Pictures and GIFs stored in the cooler (no live stream), or its own liquid screen | Untested (protocol from liquidctl) |
| Corsair Elite Capellix LCD and LCD caps, Nautilus LCD cap, iCUE LINK LCD, XC7 / XD5 / XD6 Elite LCD | HID, JPEG frames | Untested (protocol from OpenLinkHub) |
| DeepCool Digital number displays: AK400/500/500S/620 Digital (and SE), AK Digital Pro, AK G2 / AK700 Digital NYX, AG400/620, LS520/720 SE, LD240/360, LQ240/360, Assassin IV VC Vision, Morpheus; CH170 / CH270 / CH360 / CH560 / CH690 / CH510 Mesh Digital cases | HID: CPU / GPU temperature, usage, power, clock or fan speed, °C or °F | Untested (protocol from deepcool-digital-linux) |
| SteelSeries Apex OLED keyboards (Apex Pro TKL 2023 / Gen 3, Apex Pro, Apex 7, Apex 5) | HID, 128×40 one-bit frames | Untested |
| ID-Cooling FX-LCD, ASRock AIO LCD, ASUS ROG Strix SLC IV LCD (cooler screens) | HID, JPEG frames | Untested |
| ASUS ROG Ryujin III, ASUS ROG Strix Glacial, Trofeo Vision, ZMatrices, Mystique (numbers display), Lian Li HydroShift II OLED Curved (cooler screens) | USB bulk frames; the Curved also gets its 35 edge LEDs | Untested (protocol facts from Nexus) |
| HYTE Smart Hub, iBUYPOWER MiniHub (ARGB hubs) | USB serial, 4 ARGB headers | Untested (protocol facts from Nexus) |
| iBUYPOWER Chimera KM7 / KM10 keyboards and mice, MK9, MK9 Pro, MEK 4 | HID feature reports | Untested (protocol facts from Nexus) |
| Lian Li Uni Fan TL controller, TL / SL-INF LCD Flex fans, P28 V2 fans | HID / USB bulk; TL controller fans one colour each | Untested (protocol facts from Nexus) |
| Asiahorse Umbra V2 (10-port ARGB controller) | HID, LED counts read from the controller | Untested (protocol facts from Nexus) |
| Corsair Galleon 100 SD (keyboard lighting; not its Stream Deck keys) | HID, per key | Untested (protocol facts from Nexus) |
| Wi-Fi lights: Govee, Philips Hue, Nanoleaf, WLED, Yeelight, WiZ, LIFX, Kasa, Elgato | Settings → Wi-Fi lights scans the network and pairs them, then the bundled OpenRGB drives them | Untested on real lights (pairing and set-up tested against simulated devices) |
| RAM, other graphics cards, and anything else OpenRGB knows ([list](https://openrgb.org/devices_1.1.html)) | Bundled OpenRGB (SDK server) | Tested |
| Motherboard fans and temperatures | LibreHardwareMonitor (helper process) | Tested |

Razer devices are driven from OpenRazer's data rather than OpenRGB, which
didn't find all keyboard zones; [docs/razer.md](docs/razer.md) explains why
and what is left to OpenRGB.

### Older and discontinued RGB hubs

RGB hubs outlive their maker's interest: several below are no longer sold,
and their apps have moved on to newer models. Polychrome lights them without
the maker's app.

| Hub | How | Status |
|---|---|---|
| HM Hub Pro (USB hub with a screen, made for hmlab.tech's software) | Native: screen, album, brightness, bus voltage and port current | Tested |
| NZXT Hue+, Hue 2, Hue 2 Ambient, Smart Device (V1 and V2) | Bundled OpenRGB | Untested |
| Corsair Lighting Node Pro, Lighting Node Core, Commander Pro | Bundled OpenRGB | Untested |
| Thermaltake Riing and Riing Quad fan controllers | Bundled OpenRGB | Untested |
| Lian Li Uni Hub (original, AL, SL, SL V2, SL Infinity) | Bundled OpenRGB | Untested |
| ASUS ROG Aura Terminal | Bundled OpenRGB | Untested |

Lighting only: Polychrome never sends fan or pump commands to a hub, so the
fans on them keep the speed the hub gives them.

### How many devices each program supports

The most devices each program can light, as of December 2026. No program
publishes a checkable count, so these are counted from source or device lists.
Treat them as rough and check each list for your exact model.

| Program | Devices | How the number was reached |
|---|---|---|
| [SignalRGB](https://signalrgb.com/devices) | about 1,540 products (2,407 hardware IDs) | Entries on its device page, December 2026: 1,536 products covering 2,407 USB / PCI IDs (a product sold under several IDs, such as one graphics card from several board makers, is listed once). Motherboards are listed by chipset series, not board by board: 62 entries such as "ASUS B550 Series". RAM is 37 entries. It advertises "6,000+", but the page lists about 1,540 |
| Polychrome | about 2,320 | Everything its bundled OpenRGB build detects (about 1,950), plus about 370 it drives itself: 220 Razer models, 78 cooler / case / keyboard screens, 41 Skydimo strips, 4 lit monitors, ARGB hubs (HYTE, iBUYPOWER, Asiahorse), iBUYPOWER keyboards and mice, Lian Li fans, ASUS Aura USB, RGB Fusion GPUs, NZXT Kraken, Corsair Galleon, Gravastar and more. Counted from its virtual device list. Motherboards count as OpenRGB names them: 144 entries, with each ASUS, Gigabyte and ASRock lighting controller as one entry and MSI boards one per board ID |
| [OpenRGB](https://openrgb.org/devices_1.1.html) | about 1,900 (1.1), about 1,950 (current development build) | Device names in its detectors: 1,943 in 1.1 (1,895 once variants that differ only by USB ID are merged); 2,002 in master 86938c5 |
| [Aurora](https://github.com/Aurora-RGB/Aurora/wiki/Supported-Devices) | No count published | Its own support covers 9 brands (Asus, Bloody, Corsair, Alienware / LightFX, Logitech, Razer, Sony DS4 / DualSense, Wooting, Yeelight), several through the vendor's app. With OpenRGB running it also lights OpenRGB's about 1,900 |
| [Artemis](https://github.com/DarthAffe/RGB.NET) | No count published | 13 RGB.NET providers (Asus, Cooler Master, Corsair, DMX, Logitech, MSI, Novation, Pico Pi, Razer, SteelSeries, WLED, WS281x, Wooting), most through the vendor's app. With OpenRGB running it also lights OpenRGB's about 1,900 |
| [Nexus](https://hellonexus.com/) | No count published | Lights OpenRGB's catalogue (about 1,950) through its own headless OpenRGB fork, plus its own drivers for cooler screens, ARGB hubs, iBUYPOWER keyboards, Lian Li fans and a few more. Polychrome now drives those extra devices too |
| [RGBJunkie](https://rgbjunkie.com/) Lights3D | No count published | Free, Windows, in alpha (v0.2.23, December 2026): USB keyboards, mice, fans, strips, RAM and WLED placed on a 3D desk. Its [supported gear list](https://rgbjunkie.com/RGBJunkieLights3D/supported/) is searchable by brand and type but shows no total |

Polychrome also uses Aurora's per-key layouts for 62 keyboards and about 30
other devices; those are layouts for devices it already drives, not extra
devices, so they aren't in the count.

Screens (Settings → Screens) show live readings (a clock and the sensors you
pick, over a dimmed picture if you like), a picture or GIF, or the device's
own screen, with a live preview. Close the maker's app first (iCUE, NZXT CAM,
L-Connect, TRCC): only one program can drive a screen. Kraken screens keep
each picture in the cooler's memory, so they get pictures and GIFs uploaded
once per change rather than a stream of frames.

Polychrome never writes to the Aura controller's flash and never sends pump
or fan commands to USB coolers or fan hubs; it changes motherboard fan speeds
only when you switch fan control on.

Some devices save every lighting change in their own memory: the Gravastar,
and OpenRGB devices without a streaming ("Direct") mode, such as Glorious
Model O/D mice. Each write wears that memory, so Polychrome protects them.
Static, breathing and colour cycling use the device's own effects and are
written once. Games and animated effects are written only when a colour
settles for 2 s, or every 15 s while it keeps changing, and never more than
360 times an hour. The Gravastar shows one colour at a time.

Everything else goes through [OpenRGB](https://openrgb.org), which ships
unmodified in the program folder (`openrgb\`). Polychrome starts it in the
background with no window, as an SDK server on 127.0.0.1, and stops it on
exit. It listens on port 6743 (Settings), because Polychrome itself answers
OpenRGB apps on 6742. OpenRGB's detectors for the devices Polychrome drives
itself are switched off. If another OpenRGB server is already running on the
port, Polychrome uses that one instead.

RAM is lit over the SMBus, which needs the [PawnIO](https://pawnio.eu) driver
and administrator rights. **Settings > Set up RAM access** asks once (UAC),
installs PawnIO if it is missing (its official signed installer ships in
Polychrome's `pawnio` folder) and registers a scheduled task that starts the
bundled OpenRGB elevated.

Run Polychrome alone: Razer Synapse, Armoury Crate (LightingService), NZXT
CAM, SignalRGB, iCUE and Skydimo drive the same devices and will fight it.
Polychrome shows a banner when it sees them.

## Install

Download `Polychrome-<version>-windows-x64.zip` from
[Releases](../../releases), unzip it anywhere, and run `Polychrome.exe`.
Settings and the log live next to the exe if that folder is writable,
otherwise in `%APPDATA%\Polychrome`. There is nothing else to install: the
sensor helper (fans and temperatures) runs on the .NET Framework built into
Windows 10 and 11, and the PawnIO driver (RAM, motherboard fans and sensors)
is installed from Polychrome's folder the first time you set up RAM access or
full sensor access.

## Local MCP access

Start `Polychrome.exe --agents` and configure your Windows MCP client to launch the following stdio command with [uv](https://docs.astral.sh/uv/). Replace the script path with the path to your copy.

```json
{
  "mcpServers": {
    "polychrome": {
      "command": "uv",
      "args": ["run", "--no-project", "--with", "mcp==1.30.0", "python", "C:/Program Files/Polychrome/polychrome_mcp.py"]
    }
  }
}
```

The connector uses an owner-only Windows named pipe. Other processes running as that user can also make changes while `--agents` is enabled. Use `status` to get device keys, readings and screen IDs. For example, ask your agent to set the motherboard to a slow teal breathing effect at 70% brightness. The other tools are `set_lighting` and `set_display`. Changes persist. Screens must already be enabled in the app. The tools cannot change fan speeds, launch games or install drivers.

To test with virtual hardware, run `cargo build -p polychrome`, then `uv run --with mcp==1.30.0 python tools/__tests__/test_mcp.py target/debug/Polychrome.exe`.

## Building

```
.\package.ps1
```

builds `Polychrome\Polychrome.exe`, the 64- and 32-bit bridge DLLs and the
sensor helper, and downloads an OpenRGB development build (hash-checked) into
`Polychrome\openrgb\`. Needs Rust with the `i686-pc-windows-msvc` target, and
the .NET SDK for the sensor helper. `cargo test --workspace` runs the tests;
the shim test loads the built DLL, so build it first
(`cargo build -p chroma-shim`).

### Environment variables

| Variable | Effect |
|---|---|
| `POLYCHROME_DEMO` | fake devices instead of real hardware |
| `POLYCHROME_SELFTEST=dir` | demo devices + scripted screenshots into `dir`, then exit |
| `POLYCHROME_REST_PORT`, `POLYCHROME_BRIDGE_PORT` | alternate ports (the bridge DLL reads `POLYCHROME_BRIDGE_PORT` too) |
| `POLYCHROME_GHUB_PORT`, `POLYCHROME_ORGB_SERVER_PORT` | alternate ports for the G HUB stand-in (9010) and the OpenRGB SDK server (6742) |
| `POLYCHROME_GHUB_TRACE=file` | log every G HUB stand-in message as hex (grows fast) |
| `POLYCHROME_DATA`, `POLYCHROME_NO_SAVE` | settings folder / don't write settings |
| `POLYCHROME_OPENRGB_EXE` | OpenRGB.exe to run instead of `openrgb\OpenRGB.exe` |
| `POLYCHROME_PROFILE` | log frame timings every 5 s |

## Credits

Polychrome stands on the shoulders of the RGB community. A huge thank you to
these projects for everything they've proved possible:

* [OpenRGB](https://codeberg.org/OpenRGB/OpenRGB): ASUS Aura USB, GIGABYTE RGB
  Fusion GPU and the monitor protocols; also bundled, unmodified, for
  everything else
* [OpenRazer](https://github.com/openrazer/openrazer): Razer HID protocol and
  the device database
* [Project Aurora](https://github.com/Aurora-RGB/Aurora) and
  [Aurora-Wrappers](https://github.com/Aurora-RGB/Aurora-Wrappers): keyboard,
  mouse, mousepad and headset layouts, and showing that Logitech LightSync
  and Alienware LightFX games can be redirected
* [OpenRGB.NET](https://github.com/diogotr7/OpenRGB.NET) and OpenRGB's SDK
  documentation: the OpenRGB SDK protocol Polychrome answers
* [Artemis](https://github.com/Artemis-RGB/Artemis) and
  [Artemis.Plugins.Wrappers](https://github.com/Artemis-RGB/Artemis.Plugins.Wrappers):
  how keyboards with extra keys are laid out, and the LightSync / LightFX
  install points
* [SignalRGB](https://signalrgb.com): which lit monitors are out there
* [alien-tools](https://github.com/T-Troll/alien-tools) (T-Troll's AlienFX
  SDK): Alienware monitor lighting
* [CUE.NET](https://github.com/DarthAffe/CUE.NET): the Corsair CUE SDK's LED ids
* [iCUE-ReverseEngineer](https://github.com/Aytackydln/iCUE-ReverseEngineer)
  (used by Aurora's iCUE takeover): how games' Corsair SDK talks to iCUE over
  named pipes, which Polychrome answers the same way
* [liquidctl](https://github.com/liquidctl/liquidctl): NZXT Kraken lighting
* [whiwoon/aorus-rtx30-lcd](https://github.com/whiwoon/aorus-rtx30-lcd): AORUS
  LCD Edge View
* [Nexus](https://github.com/hello-nexus/nexus): protocol facts for the cooler
  screens, ARGB hubs, iBUYPOWER keyboards and Lian Li fans it drives itself,
  and the list of ARGB fans, pumps and strips with their LED counts
* A big thank you to [RGBJunkie](https://rgbjunkie.com/) for its free RGB
  tools (Hub, Lights3D, HUD, Macros and the browser effect builders) and for
  pushing what a home RGB setup can look like; RGB Wallpaper works with it too
* [RGB Wallpaper](https://github.com/qiangqiang101/RGB-Wallpaper) and
  [OpenRGB Wallpaper Engine](https://github.com/qiangqiang101/OpenRGB-Wallpaper-Engine):
  the wallpaper that draws the grid, and its UDP format
* [Skydimo controller plugins](https://github.com/Skydimo-Team/Controller.SkydimoDevice)
  (MIT): Skydimo strip protocol
* [lian-li-linux](https://github.com/sgtaziz/lian-li-linux),
  [thermalright-lcd-control](https://github.com/rejeb/thermalright-lcd-control),
  [deepcool-digital-linux](https://github.com/Nortank12/deepcool-digital-linux)
  and [G19USB](https://github.com/MagicMau/G19USB): screens on coolers and
  keyboards
* [HubScreen](https://github.com/toasty-wheeler/HubScreen): HM Hub Pro protocol
* [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)
  and [OpenHardwareMonitor](https://github.com/openhardwaremonitor/openhardwaremonitor):
  temperatures and fans
* [PawnIO](https://github.com/namazso/PawnIO) (GPL-2.0): the signed driver
  behind RAM lighting and motherboard sensors; its installer ships unmodified
* [Fan Control](https://github.com/Rem0o/FanControl.Releases): fan curves worth
  importing
* Gravastar's own WebHID configurator: Gravastar mouse protocol

These projects taught us the protocols; Polychrome's code is its own, written
from their documentation and observed behaviour. No effect code is taken from
other lighting software.

Built with [egui/eframe](https://github.com/emilk/egui),
[tray-icon](https://github.com/tauri-apps/tray-icon),
[hidapi](https://github.com/ruabmbua/hidapi-rs),
[cpal](https://github.com/RustAudio/cpal) and
[image](https://github.com/image-rs/image). Sensors come from
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)
(MPL-2.0), run in a separate helper process.

Polychrome is MIT licensed. The bundled OpenRGB is GPL-2 and the sensor
libraries are MPL-2.0 / Apache-2.0; their licences and links to their source
are in `third_party/` and in the packaged `openrgb\` and `sensors\` folders.

Not affiliated with Razer, ASUS, NZXT, GIGABYTE, Gravastar or Skydimo. All
trademarks belong to their owners.
