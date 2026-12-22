# Bring-Your-Own OS / ROM Legal & Technical Policy

## 1. Zero Copyrighted Material in Git or Releases
The following files are **strictly forbidden** from ever being committed to Git or embedded inside release plugin bundles:
- Vendor OS binaries (`*.sys`, `*.bin`, `*.rom`, `*.eprom`, `*.img`, `*.hex`, `*.s19`, `*.mid` OS updates)
- Hardware mask ROM / sample ROM dumps
- Copyrighted factory patch `.syx` banks
- Vendor service manuals, schematics, or owner manual PDFs (`*.pdf`)

All local development copies live strictly in `private-os/` (listed in `.gitignore`) and are referenced in local tests via env vars (`SYNTH_FW_PATH`, `SYNTH_ROM_PATH`). CI tests that require vendor firmware MUST skip gracefully when those env vars are unset.

## 2. First-Launch Onboarding Experience
When a user opens the plugin for the first time with no OS configured:
- The plugin MUST NOT crash, hang, or output noise — audio output stays silent (`0.0, 0.0`), status shows `EngineStatus::NoFirmware`.
- Every synthesis tab displays a clean centered architectural onboarding card explaining:
  1. Which exact OS version / file(s) the emulator runs on real emulated silicon.
  2. That no copyrighted vendor files are bundled with the plugin.
  3. Primary action button: **`CHOOSE <OS_FILENAME> / .ZIP...`** (non-blocking native file dialog; if a `.zip` update archive is chosen, automatically extract the firmware file!).
  4. Secondary action buttons: **`OPEN SETUP`** (and **`OPEN ROM BUILDER`** if the synth uses a PCM ROM with an open CC0 default).
  5. Exact persistent data folder path (`~/Library/Application Support/<slug>` on macOS, `~/.local/share/<slug>` on Linux, `%APPDATA%\<slug>` on Windows).

## 3. Runtime Import, Validation & Hot Reload
- On selection, validate file size / magic header / checksum (returning a clear human-readable error in `SETUP` if wrong file or corrupt).
- Copy validated OS/ROM into the user's local app-support folder, save its path to `settings.json`, and immediately push `Control::ReloadFirmware(settings)` to the background worker thread so the synth boots live with zero DAW restart!
- On macOS, **always** open `rfd::AsyncFileDialog` via `dispatch2::DispatchQueue::main().exec_async(...)` outside `baseview`'s frame callback to prevent `NSWindow resignKeyWindow` RefCell re-entrancy crashes!

## 4. Open CC0 1.0 Default PCM ROM (Sample-Based Synths)
When the target hardware pairs an OS with a mask PCM/Wave ROM that users may not easily dump:
- Ship a procedural **CC0 1.0 Public Domain** ROM generator (`cc0_rom.rs`) that populates the hardware's exact wave-table directory & sample format at runtime (generated in RAM/cache, zero copyrighted audio).
- Make the CC0 ROM the **default** so the moment the user drops in their OS binary, every factory/bank patch plays immediately!
- Let users switch to **External Hardware ROM** in `SETUP`/`ROM`, OR build a **Custom WAV ROM** in the `ROM` tab from their own `.wav` samples!

## 5. README Documentation
Every generated repository's `README.md` MUST include a clear **"Obtaining & Loading Firmware / ROMs"** section linking to official manufacturer support archives / public preservation indices (where legal) and explaining how to load them in the plugin's `SETUP` tab.
