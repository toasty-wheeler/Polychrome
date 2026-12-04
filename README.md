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

![Selecting LEDs on the motherboard](docs/screenshots/layout-edit.png)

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

The app that changed its lighting most recently wins, as with Razer's
software. Per device you choose whether games control it, mirror the game's
keyboard lighting onto it, or never touch it. **Virtual device testing** (at the
bottom of the Devices panel) adds devices you don't own to the grid, to test
what games and effects send: the Chroma peripheral types (keyboard, mouse,
mousemat, headset, keypad, Chroma Link, Blade laptop) and hardware by category
(LED strips and fans, keyboard, mouse, motherboard, RAM, graphics card, cooler).

### Fans and temperatures

Temperatures and fans appear on the grid next to their devices. Make a curve
(Linear, Graph, Fixed, or a Mix of other curves), pick its sensor, and drag
its dot onto any number of fans. Each fan shows its target and its actual
speed. Fans without a curve stay under BIOS control, and fan control stays off
until you switch it on. Curves can be imported from
[Fan Control](https://github.com/Rem0o/FanControl.Releases).

![Fan curves wired to fans](docs/screenshots/curve-card.png)

![A fan card: target in the middle, measured speed below](docs/screenshots/fan-spin.png)

### Ambilight strips (Skydimo)

Skydimo monitor strips, light bars and LED strips are found automatically
(serial CH340 and HID models). Pick the monitor's model, or for a generic
strip set the shape (one strip, sides, or a 3- or 4-sided frame) and the LED
count of each run. *Ambient* then follows what's on the screen: the whole
picture, its average colour, or each LED taking the screen edge nearest to
it. Every other effect works on the strip too. Virtual device testing (Devices
panel) has a virtual strip for trying it out without one.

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
bundled OpenRGB 1.1. **To check whether your device works, look it up in
[OpenRGB's supported devices list](https://openrgb.org/devices_1.1.html)**
(filter by type: graphics cards, motherboards, RAM, mice, keyboards, coolers,
LED strips and more). Anything marked supported there shows up in Polychrome.

| Device | How | Status |
|---|---|---|
| Razer Huntsman Mini | Razer HID protocol, per key | Tested |
| Other Razer keyboards / mice / mousepads | Razer HID protocol (OpenRazer data) | Untested |
| Razer zone-lit models (Cobra, DeathAdder Essential, Viper 8kHz, Cynosa Lite, Tartarus Chroma, older Blades…) and Kraken 7.1 Chroma / V2 / TE / Ultimate / Kitty V2 headsets | OpenRazer data: static colour per zone; headset memory protocol | Untested |
| Razer models OpenRazer doesn't support (Kraken V3/V4, Leviathan V2, Seiren Emote, Naga Pro V3, BlackWidow V4 Pro 75%…) | Bundled OpenRGB | Untested |

Razer devices are driven from OpenRazer's data rather than OpenRGB, which
didn't find all keyboard zones; [docs/razer.md](docs/razer.md) explains why
and what is left to OpenRGB.
| ASUS Aura USB motherboards (onboard LEDs + ARGB headers) | Aura USB direct mode | Tested (AULA3-6K75) |
| NZXT Kraken X42/X52/X62/X72 | Kraken2 HID, logo + 8-LED ring | Tested (fw 6.0.2) |
| Gravastar mice (2.4 GHz dongle) | Compx config protocol | Tested |
| GIGABYTE AORUS RTX 30 graphics cards | RGB Fusion over NVIDIA I2C | Tested (RTX 3070 Ti Master) |
| GIGABYTE AORUS LCD Edge View (graphics card screen) | NVIDIA I2C, address 0x61 | Tested (RTX 3070 Ti Master, F2.0) |
| HM Hub Pro (USB hub with a screen, C019:0401) | CDC serial | Tested (fw 1.3.7) |
| Skydimo ambilight strips, light bars and LED strips | Adalight-style serial (CH340) or HID | Untested (written from Skydimo's controller plugins) |
| Logitech G19 / G19s keyboard screen (C229) | 320×240 frames over USB; needs WinUSB on the keyboard's "Interface 0" (Zadig, once) | Untested (protocol from G19USB) |
| Lian Li Galahad II LCD / Vision, HydroShift LCD, Uni Fan TL LCD | HID, JPEG frames | Untested (protocol from lian-li-linux) |
| Lian Li Universal Screen 8.8", Lancool 207 Digital (case screen), HydroShift II LCD Circle / Square (cooler screens) | USB, JPEG frames; switched out of monitor mode only when you turn it on. HydroShift II pump and fans are left to the cooler | Untested (protocol from lian-li-linux) |
| Turzx / Turing smart screens and UsbMonitor 3.5", 5", 7" (revision A, 1A86:5722) | USB serial | Untested (protocol from turing-smart-screen-python) |
| Thermalright Vision coolers and screens (87AD:70DB) | USB, JPEG or 16-bit frames; the screen reports its size | Untested (protocol from thermalright-lcd-control) |
| NZXT Kraken Z, Kraken 2023 / Elite, 2024 Elite / Plus screens | Pictures and GIFs stored in the cooler (no live stream), or its own liquid screen | Untested (protocol from liquidctl) |
| Corsair Elite Capellix LCD and LCD caps, Nautilus LCD cap, iCUE LINK LCD, XC7 / XD5 / XD6 Elite LCD | HID, JPEG frames | Untested (protocol from OpenLinkHub) |
| DeepCool Digital number displays: AK400/500/500S/620 Digital (and SE), AK Digital Pro, AK G2 / AK700 Digital NYX, AG400/620, LS520/720 SE, LD240/360, LQ240/360, Assassin IV VC Vision, Morpheus; CH170 / CH270 / CH360 / CH560 / CH690 / CH510 Mesh Digital cases | HID: CPU / GPU temperature, usage, power, clock or fan speed, °C or °F | Untested (protocol from deepcool-digital-linux) |
| Wi-Fi lights: Govee, Philips Hue, Nanoleaf, WLED, Yeelight, WiZ, LIFX, Kasa, Elgato | Settings → Wi-Fi lights scans the network and pairs them, then the bundled OpenRGB drives them | Untested on real lights (pairing and set-up tested against simulated devices) |
| RAM, other graphics cards, and anything else OpenRGB knows ([list](https://openrgb.org/devices_1.1.html)) | Bundled OpenRGB (SDK server) | Tested |
| Motherboard fans and temperatures | LibreHardwareMonitor (helper process) | Tested |

Screens (Settings → Screens) show live readings (a clock and the sensors you
pick, over a dimmed picture if you like), a picture or GIF, or the device's
own screen, with a live preview. Close the maker's app first (iCUE, NZXT CAM,
L-Connect, TRCC): only one program can drive a screen. Kraken screens keep
each picture in the cooler's memory, so they get pictures and GIFs uploaded
once per change rather than a stream of frames.

Polychrome never writes to the Aura controller's flash and never sends pump
or fan commands to USB coolers or fan hubs; it changes motherboard fan speeds
only when you switch fan control on. The Gravastar stores its lighting in
onboard memory, so it takes static, breathing and spectrum colours only (game
frames are reduced to one colour), rate-limited to one write per 1.5 s.

Everything else goes through [OpenRGB](https://openrgb.org), which ships
unmodified in the program folder (`openrgb\`). Polychrome starts it in the
background with no window, as an SDK server on 127.0.0.1, and stops it on
exit. OpenRGB's detectors for the devices Polychrome drives itself are
switched off. If another OpenRGB server is already running on the port,
Polychrome uses that one instead.

RAM is lit over the SMBus, which needs the [PawnIO](https://pawnio.eu) driver
and administrator rights. **Settings > Set up RAM access** asks once (UAC) and
registers a scheduled task that starts the bundled OpenRGB elevated.

Run Polychrome alone: Razer Synapse, Armoury Crate (LightingService), NZXT
CAM, SignalRGB, iCUE and Skydimo drive the same devices and will fight it.
Polychrome shows a banner when it sees them.

## Install

Download `Polychrome-<version>-windows-x64.zip` from
[Releases](../../releases), unzip it anywhere, and run `Polychrome.exe`.
Settings and the log live next to the exe if that folder is writable,
otherwise in `%APPDATA%\Polychrome`. Fans and temperatures need the
[.NET 8 Runtime](https://dotnet.microsoft.com/download/dotnet/8.0) (or newer)
and, for motherboard sensors, the PawnIO driver.

## Building

```
.\package.ps1
```

builds `Polychrome\Polychrome.exe`, the 64- and 32-bit bridge DLLs and the
sensor helper, and downloads OpenRGB 1.1 (hash-checked) into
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
| `POLYCHROME_DATA`, `POLYCHROME_NO_SAVE` | settings folder / don't write settings |
| `POLYCHROME_OPENRGB_EXE` | OpenRGB.exe to run instead of `openrgb\OpenRGB.exe` |
| `POLYCHROME_PROFILE` | log frame timings every 5 s |

## Credits

Device protocols were learned from these projects' documentation and source:

* [OpenRazer](https://github.com/openrazer/openrazer): Razer HID protocol and
  the device database
* [OpenRGB](https://codeberg.org/OpenRGB/OpenRGB): ASUS Aura USB and GIGABYTE
  RGB Fusion GPU; also bundled, unmodified, for everything else
* [liquidctl](https://github.com/liquidctl/liquidctl): NZXT Kraken lighting
* [whiwoon/aorus-rtx30-lcd](https://github.com/whiwoon/aorus-rtx30-lcd): AORUS
  LCD Edge View
* [Skydimo controller plugins](https://github.com/Skydimo-Team/Controller.SkydimoDevice)
  (MIT): Skydimo strip protocol
* [HubScreen](https://github.com/toasty-wheeler/HubScreen): HM Hub Pro protocol
* Gravastar's own WebHID configurator: Gravastar mouse protocol

Built with [egui/eframe](https://github.com/emilk/egui),
[tray-icon](https://github.com/tauri-apps/tray-icon),
[hidapi](https://github.com/ruabmbua/hidapi-rs),
[cpal](https://github.com/RustAudio/cpal) and
[image](https://github.com/image-rs/image). Sensors come from
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)
(MPL-2.0), run in a separate helper process. Effects are written from
scratch; no effect code is taken from other lighting software.

Polychrome is MIT licensed. The bundled OpenRGB is GPL-2 and the sensor
libraries are MPL-2.0 / Apache-2.0; their licences and links to their source
are in `third_party/` and in the packaged `openrgb\` and `sensors\` folders.

Not affiliated with Razer, ASUS, NZXT, GIGABYTE, Gravastar or Skydimo. All
trademarks belong to their owners.
