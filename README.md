# FIFINE SC3 RGB+ for Linux and Windows

English · [Русский](README.ru.md)

A Linux-first native controller for [FIFINE SC3 RGB+ v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2) and the FIFINE AmpliGame SC3 mixer (`3142:0c33`). Linux is the primary platform. The same PySide6 desktop interface and Rust backend also support Windows 10 (1809+) and Windows 11 x64, using native Windows HID for USB communication.

The Linux build and physical SC3 are tested on Linux Mint 22.3 x86-64. The Windows build and one physical SC3 are tested on Windows 10 Pro x64 (build 19045); Windows 11 hardware validation is pending. [Main window](docs/preview.png) · [Lighting effects](docs/effects.png)

See [Windows support, installation and verification scope](docs/windows.md).

## Install a package (x86-64)

Download a package from [release 0.3.3](https://github.com/4eloveek/fifine-sc3-rgb-plus-linux/releases/tag/v0.3.3), or see the [build instructions](packaging/README.md) for producing packages in `dist/`. Run the install command from the directory containing the corresponding file.

| Distribution | Install |
| --- | --- |
| Linux Mint, Ubuntu, Debian | `sudo apt install ./sc3-rgb-plus_0.3.3-1_amd64.deb` |
| Fedora 44 | `sudo dnf install ./sc3-rgb-plus-0.3.3-1.fc44.x86_64.rpm` |
| openSUSE Tumbleweed | `sudo zypper install --allow-unsigned-rpm ./sc3-rgb-plus-0.3.3-1.x86_64.rpm` |
| Arch Linux, Manjaro | `sudo pacman -U ./sc3-rgb-plus-0.3.3-1-x86_64.pkg.tar.zst` |
| Windows 10 1809+, Windows 11 x64 | `sc3-rgb-plus-0.3.3-windows-preview-x64-Setup.exe` (portable ZIP also available) |

Version `0.3.3-1` upgrades the earlier `0.3.2` packages. Build the Arch-style package on the target distribution to match its system libraries. Linux system packages install the udev rule for SC3 and FlashBoot; unplug and reconnect the mixer after installing. Open **FIFINE SC3 RGB+** from the application menu, or run `sc3-rgb-plus --demo` to try it without a mixer. The default language is English; select **Русский** in **Settings → Language** to switch and save it.

Windows users can run the Setup installer or extract the portable ZIP; Python and Rust are not required. Windows actions can launch `.exe` files and `.lnk` shortcuts. Firmware images are downloaded and validated separately and are not included in the Windows bundle.

### AppImage

The AppImage includes Python and PySide6 and runs on x86-64 Linux with glibc 2.34 or newer and the usual desktop libraries. It uses the system's `curl` for firmware downloads and `gio` for `.desktop` shortcuts.

```bash
chmod +x sc3-rgb-plus-0.3.3-x86_64.AppImage
./sc3-rgb-plus-0.3.3-x86_64.AppImage --demo
./sc3-rgb-plus-0.3.3-x86_64.AppImage --install-desktop
```

Run the image without arguments to connect to the mixer. `--install-desktop` adds a shortcut and icon for your user; run it again if you move the image. If FUSE is unavailable, run with `--appimage-extract-and-run --demo` to try it, or use `--appimage-extract` and run `squashfs-root/AppRun` from a permanent location for menu and login launches.

For USB access, install the `70-fifine-sc3-rgb.rules` file included next to the AppImage (also [available in the project](udev/70-fifine-sc3-rgb.rules)):

```bash
sudo install -Dm644 70-fifine-sc3-rgb.rules /etc/udev/rules.d/70-fifine-sc3-rgb.rules
sudo udevadm control --reload-rules
```

Unplug and reconnect the mixer. See [AppImage dependencies](packaging/README.md#appimage-runtime-dependencies) if Qt reports a missing system library.

### Windows

The Windows installer and portable ZIP support x64 Windows 10 version 1809 or newer and Windows 11. The native Rust backend uses the standard Windows HID driver. The Windows port has been physically tested on Windows 10 with one SC3; Windows 11 still needs a hardware test. See [Windows installation and verification details](docs/windows.md).

## Run from source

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
- **More effects** includes **Rainbow Wave**, **Matrix**, and **Ripple** for RGB Zones. Rainbow colors move from button to button, Matrix sends green drops down the panel, and Ripple spreads your selected color from the center. **Color Matrix** keeps all 12 zones lit in different colors and fades smoothly between shuffled palettes. The preview animates every zone; each effect has its own speed and can be saved as a preset.
- **More effects → Button Flash** sets four colors for button feedback. On release, CUSTOM A–D briefly change the color of the whole mixer before it fades back.
- Under **Settings → Custom Buttons → Choose App**, assign a `.desktop` entry or an executable to each button. **Enable Custom Button Shortcuts** uses silent USB events on firmware with CBTN v4. Actions run on button release. **Test App** launches an assignment independently of the physical button.
- **Start with Linux** restores the saved configuration at login. The window can stay in the system tray or start minimized when the tray is unavailable. Settings are stored in `~/.config/sc3-rgb-plus/settings.json`, or under `$XDG_CONFIG_HOME` if set.

## Firmware

- [RGB Zones LIN2](docs/rgb-zones.md) is the recommended firmware. It includes Line In routing and fixes repeated CUSTOM A–D events in Windows. On a mixer running RGB+ 1.5 with CBTN v4, select **Settings → Updates → Install RGB Zones (LIN2)**; on an earlier RGB Zones build, select **Update RGB Zones (LIN2)**. The app downloads the ready LIN2 image from this repository's [GitHub Release](https://github.com/4eloveek/fifine-sc3-rgb-plus-linux/releases/tag/v0.3.1-1), verifies its SHA-256, CRC and MVA structure, then prepares and verifies the 103-step smooth brightness LIN2 build locally before asking for confirmation. LIN1 remains available as a rollback in **Settings → Troubleshooting**.
- If the mixer is running Stock V22 or RGB+ 1.4, first use **Update Firmware** to install regular RGB+ 1.5. With RGB Zones installed, use **Identify RGB Zones…** to test the panel or **Restore RGB+ 1.5** to return to the regular version.
- **Settings → Troubleshooting → Restore Original Firmware** restores Stock V22. If an update is interrupted, unplug and reconnect the mixer to its original USB port so the app can associate it with FlashBoot. In **Recovery mode**, install LIN2, restore RGB+ 1.5, or restore Stock V22 without moving to another port. Firmware data writes wait up to 5 seconds for FlashBoot preparation. Logs are available under **Firmware Logs**.
- The updated Linux backend recognizes LIN2 and preserves its USB interrupt toggle. Use this release for a mixer already running LIN2; the older Linux `0.3.1-1` backend does not include this compatibility fix. See [the LIN2 investigation](docs/cbtn-windows.md).

Firmware images are downloaded when selected and are not included in the application packages.

### Line In routing

In `0.2.9`, **Settings → Audio → Line In routing** offers **Headphones only**, **USB microphone only** and **Headphones and USB microphone**. Update RGB Zones first to enable the control on your SC3. It changes where the Line In signal goes while keeping the physical microphone active. The default is both outputs, using the original mix. The app saves the choice and applies it again when the mixer reconnects. `--demo` previews the setting without a mixer.

## Development and diagnostics

```bash
target/release/sc3-rgb-backend status
target/release/sc3-rgb-backend probe
target/release/sc3-rgb-backend verify-image rgb /path/to/firmware.mva
target/release/sc3-rgb-backend verify-image rgb-zones
target/release/sc3-rgb-backend verify-image rgb-zones-cbtn
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
QT_QPA_PLATFORM=offscreen python3 tests/smoke_gui.py
```

`status` reads USB identifiers; `probe` reads the active firmware signature. `verify-image` validates an image without contacting the mixer (`rgb`, `rgb-zones` for LIN1, `rgb-zones-cbtn` for LIN2, or `stock`). Without a path, the RGB Zones targets download their fixed GitHub Release assets and verify the expected SHA-256, CRC and MVA structure. Use the event counter in **Custom Buttons** when the app is receiving buttons directly over USB; the passive `watch-buttons` command uses `hidraw`.

## Credits and license

The interface, artwork, and protocol reference come from [wopln/FIFINE-SC3-RGB-Plus v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2). The RGB Zones build uses the SC3 firmware research and tooling from [dank0i/sc3](https://github.com/dank0i/sc3). See [LICENSE](LICENSE).
