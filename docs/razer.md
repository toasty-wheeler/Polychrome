# Razer support: OpenRazer, not OpenRGB

Polychrome drives Razer devices itself, from **OpenRazer's** device data,
and turns the matching Razer detectors **off** in the bundled OpenRGB. Only
Razer devices OpenRazer can't drive at all are left to OpenRGB, so that they
still work.

This note says why, so the choice isn't undone by accident.

## Why OpenRazer and not OpenRGB

1. **Complete layouts.** OpenRazer describes each model the way Razer's
   firmware addresses it: the full LED matrix (rows × columns) for per-LED
   devices, and the exact zones (logo, scroll wheel, backlight, side strips)
   for the rest. Polychrome draws keyboards from that matrix and maps it onto
   the Chroma SDK keyboard grid, so every key gets its own colour and game
   lighting lands on the right keys. With OpenRGB the owner's keyboard did not
   come up with all its zones; with the OpenRazer data it did. That was the
   reason this project originally switched Razer over (December 2026).

2. **One driver per device.** A Razer device has a single feature-report
   buffer that every program talking to it shares. If OpenRGB and Polychrome
   both open it, their commands and answers interleave, and OpenRGB also
   switches the device into its own mode when it detects it. A detector that
   is turned off means OpenRGB never opens the device at all, which is the
   only reliable way to keep the two apart. (Polychrome's transport already
   skips answers that aren't to its own command, because Razer's Synapse
   service causes the same problem.)

3. **Game lighting.** Polychrome is also a Razer Chroma SDK server. Driving
   Razer devices natively lets Chroma frames from games go straight to the
   matrix cells the SDK means, with no translation through another program.

4. **The reference for the protocol.** OpenRazer is where Razer's protocol is
   documented and where new models are added first. Polychrome uses its facts
   (ids, matrix sizes, transaction ids, which commands a model takes), not its
   code, and regenerates the tables from a current checkout (below).

## What goes where

Polychrome drives (OpenRazer data):

| Kind | Table | How it's lit |
|---|---|---|
| Per-LED devices (keyboards, most mice, mousemats, docks…) | `crates/polychrome/src/devices/razer_db.rs` | Custom frames, every LED |
| Zone devices (older/budget mice, Cobra, DeathAdder Essential, Viper 8kHz, Cynosa Lite, Tartarus Chroma, Blade 2018–2021 base models, Book 13…) | `devices/razer_zones.rs` | A static colour per zone |
| Kraken headsets with colour (7.1 Chroma, 7.1 V2, Tournament Edition, Ultimate, Kitty V2) | `devices/razer_headset.rs` | OpenRazer's memory-write protocol |
| Models confirmed on real hardware | `MODELS` in `devices/razer.rs` | Drawn layouts (e.g. Huntsman Mini) |

Left to the bundled OpenRGB, because OpenRazer has no support for them (as of
OpenRazer 2026-12-01): Kraken V3 / V3 X / V3 HyperSense / V4 / Kitty V2 Pro /
Kitty V3 Pro and the original Kraken 7.1 (on/off only), Leviathan V2 / V2 X,
Tiamat 7.1 V2, Seiren Emote, Naga Pro V3, Naga Classic, Naga Trinity (one-off
command), Mamba Hyperflux, BlackWidow V4 Pro 75%, Huntsman V3 HE Mini, Hanbo
Chroma, Thunderbolt 5 Dock, Chroma PC Case Lighting Kit and the Chroma
Addressable RGB Controller (special handling in OpenRazer).

When OpenRazer adds one of these, regenerating the tables moves it to
Polychrome automatically, and its OpenRGB detector is turned off.

### Unknown Razer devices

A Razer device in neither OpenRazer's data nor OpenRGB's is still tried
natively, as one colour zone, so it shows up rather than disappearing.

## How it's decided in code

- `devices::razer::supported(pid)`: the model is in any OpenRazer table above.
- `devices::drives_natively(vid, pid)`: Polychrome drives this USB id (Razer
  via `supported`, plus ASUS Aura USB, NZXT Kraken X and Gravastar).
- `openrgb_host::is_native_detector(name)`: an OpenRGB detector is turned off
  only when Polychrome drives **every** USB id it covers. The detector → id
  table is `devices/openrgb_detectors.tsv`, generated from the bundled
  OpenRGB's source.
- `devices::openrgb::is_native`: any OpenRGB device whose USB id Polychrome
  drives is hidden, as a second guard.
- `devices::razer::scan` skips unknown Razer models that OpenRGB supports.

### A bug to not reintroduce

Until December 2026 Polychrome turned off *every* OpenRGB detector named
"Razer …" and claimed *every* Razer USB id, including models missing from its
own table. Those devices (58 USB ids, mostly headsets, speakers and newer
mice) ended up with no driver at all. Never disable a detector, or claim a
device, by name or vendor alone: always check that Polychrome can actually
drive that USB id.

## Zone devices and the device's memory

OpenRazer's static-colour commands take a storage byte: 0x01 saves the colour
in the device, 0x00 doesn't. Effects change colours many times a second, so
Polychrome sends 0x00, and only falls back to 0x01 (at most two writes a
second) if a device refuses it. It also only sends a zone when its colour
changes.

## Updating

- **OpenRazer data** (new Razer models):
  `tools/razer-db/regen.sh <openrazer clone>` regenerates `razer_db.rs` and
  `razer_zones.rs`. Kraken headset addresses live in `razer_headset.rs`
  (from OpenRazer's `razerkraken_driver`).
- **Bundled OpenRGB version** (in `package.ps1`): regenerate the detector
  table from that release's source with
  `python3 tools/openrgb-detectors/gen.py <OpenRGB source> > crates/polychrome/src/devices/openrgb_detectors.tsv`.
  Detector names change between OpenRGB releases (capitalisation included),
  so the table must match the bundled build.
