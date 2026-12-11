# FIFINE SC3 RGB+ for Linux

English · [Русский](README.ru.md)

A native Linux port of [FIFINE SC3 RGB+ v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2) for the FIFINE AmpliGame SC3 mixer (`3142:0c33`). A Rust backend handles USB, lighting, shortcuts, and firmware. The PySide6 desktop app communicates with it over newline-delimited JSON.

Tested on Linux Mint 22.3 (x86-64). [Main window](docs/preview.png) · [Lighting effects](docs/effects.png)

## Getting started

You need Rust 1.88 or newer, a C compiler, Python 3.10 or newer with `venv`, `curl` for firmware downloads, and `gio` for launching `.desktop` entries. The Python dependencies are installed by `pip` below.

```bash
git clone https://github.com/4eloveek/fifine-sc3-rgb-plus-linux.git
cd fifine-sc3-rgb-plus-linux
python3 -m venv .venv
source .venv/bin/activate
python3 -m pip install -e .
cargo build --release --locked
python3 -m sc3rgb
```

Run `python3 -m sc3rgb --demo` to try the interface without a mixer. English is the default. Select **Русский** under **Settings → Language** to switch immediately; the choice is saved for the next launch.

### USB access

From the repository root, install the udev rule once, then unplug and reconnect the mixer:

```bash
sudo install -m 644 udev/70-fifine-sc3-rgb.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
```

The same commands are available in **Settings → Troubleshooting → USB access**. Run the app as your regular user.

## Lighting and CUSTOM A–D

- Edit colors with the HSV wheel or HEX and RGB fields. The app includes static and animated effects, adjustable speed and brightness, and presets. **Apply** saves the current settings; **Stop** restores the mixer's built-in lighting.
- With [RGB Zones firmware](docs/rgb-zones.md), click a button in the mixer preview to edit that zone's color and brightness. The preview shows all 12 zones together. The RGB button and lower indicator share a zone. **Apply** saves the complete palette.
- **More effects → Button Flash** sets four colors for button feedback. On release, CUSTOM A–D briefly change the color of the whole mixer before it fades back.
- Under **Settings → Custom Buttons → Choose App**, assign a `.desktop` entry or an executable to each button. **Enable Custom Button Shortcuts** uses silent USB events on firmware with CBTN v4. Actions run on button release. **Test App** launches an assignment independently of the physical button.
- **Start with Linux** restores the saved configuration at login. The window can stay in the system tray or start minimized when the tray is unavailable. Settings are stored in `~/.config/sc3-rgb-plus/settings.json`, or under `$XDG_CONFIG_HOME` if set.

## Firmware

- [RGB Zones](docs/rgb-zones.md) is the recommended firmware. On a mixer running regular RGB+ 1.5 with CBTN v4, select **Settings → Updates → Install RGB Zones**. The app downloads the verified upstream image, applies the patch locally, and then asks for confirmation. **Choose RGB Zones File…** accepts the same image built separately.
- If the mixer is running Stock V22 or RGB+ 1.4, first use **Update Firmware** to install regular RGB+ 1.5. With RGB Zones installed, use **Identify RGB Zones…** to test the panel or **Restore RGB+ 1.5** to return to the regular version.
- **Settings → Troubleshooting → Restore Original Firmware** restores Stock V22. If an update is interrupted, reconnect the mixer to its original USB port so the app can associate it with FlashBoot. Logs are available under **Firmware Logs**.

Firmware binaries are obtained separately. See [STATUS.md](STATUS.md) for which operations have been checked on physical hardware and which have been simulated.

## Development and diagnostics

```bash
target/release/sc3-rgb-backend status
target/release/sc3-rgb-backend probe
target/release/sc3-rgb-backend verify-image rgb /path/to/firmware.mva
target/release/sc3-rgb-backend verify-image rgb-zones
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
QT_QPA_PLATFORM=offscreen python3 tests/smoke_gui.py
```

`status` reads USB identifiers; `probe` reads the active firmware signature. `verify-image` validates a file without contacting the mixer (`rgb`, `rgb-zones`, or `stock`). For `rgb-zones` without a path, it prepares the image locally from the upstream download and verifies the result. Use the event counter in **Custom Buttons** when the app is receiving buttons directly over USB; the passive `watch-buttons` command uses `hidraw`.

## Credits and license

The interface, artwork, and protocol reference come from [wopln/FIFINE-SC3-RGB-Plus v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2). The RGB Zones build uses the SC3 firmware research and tooling from [dank0i/sc3](https://github.com/dank0i/sc3). See [LICENSE](LICENSE).
