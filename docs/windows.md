# Windows x64 preview · предварительная Windows-версия

The Windows port uses the existing PySide6 interface and a **Rust backend**.
The native HID implementation is adapted from
[FIFINE SC3 RGB+ v2.5.2](https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2):
`Services/HidDeviceClient.cs` and `Updater/SC3FirmwareTool.Core/HidTransport.cs`.
Both upstream and this application use the standard Windows HID driver.

The portable ZIP and installer target **Windows 10 version 1809 or later
(build 17763+) and Windows 11, x64**. The same package serves both systems.
The Windows build is included alongside the Linux packages in release
`v0.3.1-1`. It is physically tested on Windows 10 build 19045 with one SC3;
Windows 11 and other controllers still need hardware validation.

Python 3.12 and the pinned PySide6/Qt 6.12.1 runtime support both systems.
Qt's [platform requirements for 6.12.1](https://github.com/qt/qtdoc/blob/v6.12.1/doc/src/platforms/supported-platforms.qdocinc)
set the Windows 10 minimum to 1809. Keep Qt on the 6.12 series while Windows 10
is a target: Qt 6.13 will drop Windows 10 support. The Rust transport uses
Windows APIs available on Windows 10; firmware downloads use the system's
`System32\curl.exe`.

## Implemented

- MI_04 control reports, MI_03 CBTN v4 interrupt reports, cancellable overlapped
  I/O and report-ID framing in Rust using Win32 APIs.
- Normal SC3 and FlashBoot discovery through SetupAPI. Physical USB location
  paths and arrival dates associate the bootloader and subsequent reconnects
  with the selected mixer, including a reused Windows HID path.
- Shared lighting, RGB Zones, four per-zone animations, presets, Line In routing,
  firmware hash/structure verification, update algorithm and simulated transport.
- `.exe` / `.lnk` launch via the Windows shell; Start Menu shortcuts in Choose App.
- Settings and firmware logs in `%APPDATA%\sc3-rgb-plus`; per-user login launch
  under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- Single-controller lock, tray, EN/RU interface, packaged backend discovery.
- PyInstaller portable bundle and Inno Setup installer, with a demo-only packaged
  self-test. The existing RGB Zones firmware is shared between Windows and Linux.

## Build on Windows

On Windows 10 or 11 x64, install Rust 1.88+ with the MSVC toolchain, Visual Studio Build Tools with the
Windows SDK/C++ workload, Python **3.12 x64**, and Inno Setup 6. Use PowerShell
from the project root:

```powershell
py -3.12 -m venv .venv-windows
.\.venv-windows\Scripts\python.exe -m pip install -r packaging/windows/requirements.txt
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
$env:QT_QPA_PLATFORM = "offscreen"
.\.venv-windows\Scripts\python.exe -B tests/smoke_gui.py
Remove-Item Env:QT_QPA_PLATFORM
.\.venv-windows\Scripts\python.exe packaging/build-windows.py
```

Use `--iscc "C:\path\ISCC.exe"` if Inno Setup is elsewhere. `--skip-installer`
builds only the portable ZIP. `--backend C:\path\sc3-rgb-backend.exe` permits a
separately compiled backend. The builder verifies version matching and runs the
packaged Qt/Rust demo test before producing artifacts in `dist/windows/`:

- `sc3-rgb-plus-0.3.1-windows-preview-x64.zip`
- `sc3-rgb-plus-0.3.1-windows-preview-x64-Setup.exe`
- `SHA256SUMS`

Users do not need Python or Rust installed. Keep the entire portable directory
together. From that directory, `sc3-rgb-plus.exe --demo` previews the application;
the normal launch connects to the mixer. Firmware images are downloaded and
validated separately, not bundled with the application.

The `.github/workflows/windows.yml` workflow builds and tests on a Windows runner
and uploads build artifacts. It does not publish a GitHub release.

## Validation boundaries

The first local build was cross-compiled with MinGW and packaged using Windows
Python 3.12 / PySide6 6.12.1 in Wine 11.15. Windows Rust tests and the Qt/Rust demo
passed there, as did the packaged demo, installation to a path with spaces,
the installed demo and uninstallation. Linux Rust tests and Qt demo also passed.
The GitHub Actions workflow runs the native MSVC checks, Qt/Rust demo and
packaged Windows self-test before uploading the portable ZIP and Setup installer.
This automated build does not replace physical Windows hardware validation.

On physical Windows 10 build 19045, the MSVC build, native Rust tests and the
Qt/Rust demo now pass. Hardware tracing confirms a different boundary: only the
first CUSTOM release reaches ReadFile; firmware counters continue increasing.
Reopening the HID handle does not restore delivery; a physical reconnect permits
one more event. The received event and Test App both launch the assigned shortcut
successfully. See [physical evidence and the experimental LIN2 candidate](cbtn-windows.md).
After explicit authorization, LIN2 was flashed and verified on the same physical
port. It restores repeated events: 29 physical A–D releases reached the app,
22 assigned launches succeeded, including after a two-minute pause, shortcut
disable/re-enable and USB reconnect. The user confirmed normal audio and lighting.
One initial updater timeout left FlashBoot available; a subsequent complete,
verified session succeeded. Its exact timeout cause remains unresolved; operation
context logging and recovery from the associated bootloader are now available.
The standard RGB Zones image remains LIN1; LIN2 is still an experimental firmware
repair. It has now been physically validated on Windows 10 and Linux Mint 22.3.
Linux package revision `0.3.1-2` recognizes LIN2 and preserves its interrupt toggle;
the older `0.3.1-1` Linux package does not and must not be used with that firmware.

The first physical Windows 10 trial detected the mixer but stopped with
`Invalid Windows HID report length or report ID`. The control transport now
accounts for Windows reporting the payload length without the synthetic zero
Report ID (256 bytes in a 257-byte buffer, or 8 in a 9-byte feature buffer).
It also handles an unspecified completion count as documented by HIDClass and
preserves explicitly short replies for protocol validation. This behavior is
described by [HIDAPI's Windows `hid_get_report`](https://github.com/libusb/hidapi/blob/hidapi-0.14.0/windows/hid.c)
and the [HIDClass input-report contract](https://learn.microsoft.com/windows-hardware/drivers/ddi/hidclass/ni-hidclass-ioctl_hid_get_input_report).
Three regression tests cover firmware identification, feature acknowledgements,
short replies and invalid framing. The user confirmed that the corrected build
identifies the physical SC3 and changes its lighting on Windows 10.

For a read-only diagnostic, close the application (including its tray icon),
open PowerShell in the installed or extracted directory and run:

```powershell
.\sc3-rgb-backend.exe probe
```

This queries the firmware identity without changing mixer settings. If report
framing is invalid, the error includes the IOCTL, completion count, buffer size
and Report ID. Updating the application for this fix does not require flashing
the mixer.

## Repeated CUSTOM buttons and regression review

The next Windows 10 trial received one physical button event, then stopped
incrementing the app's counter, while **Test App** continued launching programs.
This isolates the reported failure to the event input path. The revised reader
keeps the same overlapped `ReadFile` pending during idle waits, matching the
upstream event-driven design. Previously it cancelled every 100 ms and could
discard an event completing at the cancellation boundary. Shutdown cancels and
reaps the outstanding read before releasing its buffers.

The Linux fix for neutral reports during startup drain is now shared by both
transports. Transient RGB/Line In control errors also schedule reconnection when
shortcuts are disabled. The Windows tests exercise 64 queued/repeated A–D events,
an event after idle, disconnect, cancellation, reader reuse, malformed reports,
and repeated `.exe`/`.lnk` launches with Unicode paths and shortcut arguments.
The earlier Wine build passed 46 Windows Rust tests and 38 Linux tests.
The current MSVC build passes 49 native Windows tests. The full Qt/Rust demo
passes on Windows 10; earlier Linux/Wine results cover the preceding build.

The Linux DATA0 workaround uses `USBDEVFS_RESETEP`, which the standard Windows
HID API does not expose. Persistent reads do **not** demonstrate that the same
physical USB toggle issue is resolved on Windows. The subsequent physical test
required the LIN2 firmware fix described above. Recurring FC/02 polling is deliberately absent: upstream
[v2.5.1 release notes](https://github.com/wopln/FIFINE-SC3-RGB-Plus/blob/v2.5.2/RELEASE_NOTES.md)
identify it as a cause of full-mixer/audio freezes.

**Settings → Custom Buttons → Check Button Input** makes one FC/02 diagnostic
query and displays the firmware release counter, last button, runtime mode and
the app's received-event total. Compare the change in these counters before and
after three releases; their absolute values need not match. The snapshot never
launches an app. If the firmware counter advances while the app counter stays
fixed, delivery through the HID/USB path is still stalled. The snapshot format
comes from upstream `Services/CustomButtons.cs` (`Sc3QueryReply.TryParse`).

| Previous fix / behavior | Current Windows check | Remaining physical check |
| --- | --- | --- |
| HID control length / Report ID | Native tests, detection, lighting, feature entry and 406 firmware sector ACKs pass on Windows 10 | Other controllers / Windows 11 |
| Repeated A–D, idle waits, neutral startup packets | Pipes and runtime tests; 29 physical LIN2 events, pause, off/on and reconnect pass | Sleep/resume and other controllers |
| No stale launch, Test App, `.exe` / `.lnk` | Startup drain, separate diagnostics, native repeated shell tests; 22 physical assigned launches pass | Other applications / desktop environments |
| Temporary USB failure without shortcuts | Reconnection is scheduled; draft color and saved Line In mode survive in tests | Actual device disconnect/sleep and resume |
| Old settings/presets, per-zone brightness and speed slots | Shared Rust tests and Qt preset round trips pass | Visual brightness on the mixer |
| RGB/HEX, secondary colors, Button Flash, Stop and zone test exit | Qt/Rust demo passes; zone mapping and frame tests pass | Concurrent sound and physical LEDs |
| Rainbow Wave, Matrix, Color Matrix, Ripple | Shared Rust frame tests and live Qt preview pass | Physical animation timing |
| EN/RU switching, unsaved edits, long labels at 1060×660 | Full Qt demo passes on Windows and Linux | Desktop DPI/font variations |
| Line In acknowledgement, legacy firmware, reconnect preference | Simulated replies, saved settings and Qt controls; all three LIN2 routes acknowledged on hardware | Headphone/USB routing with audio, fader and mute |
| Firmware SHA/structure, same-port recovery, stale/wrong ACKs, RGB Zones rollback | Simulated tests pass; authorized LIN2 install and same-port recovery succeeded on SC3 | Exact initial timeout cause; physical rollback only by separate request |
| Settings replacement, second-instance lock, autostart quoting | Windows file/lock/quoting tests pass; login/tray paths reviewed | Windows login, tray and sleep session |

Cross-compilation, Wine, Windows CI and physical SC3 tests are distinct checks.
Wine cannot establish correct Windows USB behavior. Before treating this port
as hardware-tested, verify on a physical Windows machine:

1. Read-only `sc3-rgb-backend.exe status` and `probe`, including USB location.
2. All 12 RGB zones, animations and concurrent audio playback/capture.
3. Repeated A–D releases, no stale launch on startup, disable/re-enable,
   reconnect and sleep/resume.
4. Line In routes and restoration after reconnect; `.exe` and `.lnk` launches,
   settings, tray and login launch from the installed application.
5. Firmware update/recovery and verification after reconnect, only when an
   explicit hardware-flashing test is requested.

Установщик и переносимая версия рассчитаны на **Windows 10 1809 и новее и
Windows 11, x64**. Для обеих систем используется один комплект.
Исходный интерфейс, эффекты и пресеты переиспользуются. USB, действия кнопок,
настройки и прошивка остаются в Rust. Сборка и демо не означают проверку работы
SC3 под Windows; состояние испытаний фиксируется в локальном `STATUS.md`.
