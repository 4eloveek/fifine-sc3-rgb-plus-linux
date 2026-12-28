//! The RGB+ v2.5.2 update sequence, with Linux-specific USB discovery isolated
//! behind `Adapter`. Based on the upstream MIT updater and its protocol tests.

use crate::{
    error,
    usb::{self, Device, Firmware, Kind, Profile, Reports},
    Error, Result,
};
use crc::{Crc, CRC_16_XMODEM};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[path = "smooth_lin2_patch.rs"]
mod smooth_lin2_patch;

#[cfg(test)]
#[path = "firmware_tests.rs"]
mod tests;

const MVA_LEN: usize = 1_726_821;
const MAX_DOWNLOAD: usize = 30_000_000;
const RGB_URL: &str = "https://raw.githubusercontent.com/wopln/FIFINE-SC3-RGB-Plus/5f76e84542e365fbbac5eeee1542b57d21ba2a10/firmware/candidates/mod15/SC3-V22-RGB-Mod-1.5-CustomButtons.mva";
const RGB_ZONES_LIN1_URL: &str = "https://github.com/4eloveek/fifine-sc3-rgb-plus-linux/releases/download/v0.3.1-1/SC3-RGB-Zones-LIN1.mva";
const RGB_ZONES_LIN2_URL: &str = "https://github.com/4eloveek/fifine-sc3-rgb-plus-linux/releases/download/v0.3.1-1/SC3-RGB-Zones-LIN2.mva";
const STOCK_URL: &str = "https://drive.usercontent.google.com/download?id=1m-0rOcdrf68bRVfFfszwq_mcGg26tLt-&export=download&confirm=t";
const BOOT_ACK: &[u8] = b"\x55\x01\x00\x03\x04\x00\x08\x00";
const IO_TIMEOUT: Duration = Duration::from_secs(2);
// The first block after section preparation can be delayed on slower hosts or
// flash chips. Keep the vendor command timeout, but allow data blocks to wait
// through preparation instead of failing a recoverable FlashBoot session.
const BLOCK_TIMEOUT: Duration = Duration::from_secs(5);
const ERASE_TIMEOUT: Duration = Duration::from_millis(6500);
const ERASE_POLLS: usize = 16;
const SECTOR: usize = 4096;
const CODE_LEN: usize = 0x124418;
const CONST_LEN: usize = 0x70f31;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Rgb,
    RgbZones,
    RgbZonesCbtn,
    RgbZonesCbtnSmooth,
    Stock,
}

impl Target {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB+ Firmware 1.5 (CBTN v4)",
            Self::RgbZones => "RGB Zones with Line In routing (LIN1)",
            Self::RgbZonesCbtn => "RGB Zones with CUSTOM A-D and Line In (LIN2)",
            Self::RgbZonesCbtnSmooth => {
                "RGB Zones with CUSTOM A-D, Line In and smooth brightness (LIN2)"
            }
            Self::Stock => "Original Stock V22",
        }
    }

    pub fn sha256(self) -> &'static str {
        match self {
            Self::Rgb => "02dacd0f2692e4ea064647378718047ded3c197081b53a26a95a0e8bdf6f9acf",
            // Reproducible image from firmware/build_rgb_zones.py; see docs/rgb-zones.md.
            Self::RgbZones => "6ceff322b51ae08bdd0b42b419354d8135cc9d7e97e1477d4d46b3cb6bef30c7",
            Self::RgbZonesCbtn => {
                "10af01dc6cdf7cb089108cc1c0cb6bc741ac73907c30cd731d9dcdfe7fdd3cd3"
            }
            // Smooth LIN2 from firmware/build_smooth.py; see docs/smooth-brightness.md.
            Self::RgbZonesCbtnSmooth => {
                "960c92f56e1c653761ccb33bf7a50da5868645a476d4093a0fb5ffeb1bf69d28"
            }
            Self::Stock => "01a282431c3d82ffd64aa7095f8e151893f459094e2c5ee08010dba430cffcdd",
        }
    }

    fn crc(self) -> u16 {
        match self {
            Self::Rgb => 0xfb45,
            Self::RgbZones => 0x7427,
            Self::RgbZonesCbtn => 0x3964,
            Self::RgbZonesCbtnSmooth => 0xf738,
            Self::Stock => 0x4531,
        }
    }

    fn matches(self, profile: &Profile) -> bool {
        match self {
            Self::Rgb => {
                profile.firmware == Firmware::Rgb15 && profile.current() && profile.buttons
            }
            Self::RgbZones => {
                profile.supports_line_in() && profile.buttons && !profile.interrupt_toggle_fixed
            }
            Self::RgbZonesCbtn => {
                profile.supports_line_in()
                    && profile.buttons
                    && profile.interrupt_toggle_fixed
                    && !profile.smooth_brightness
            }
            Self::RgbZonesCbtnSmooth => {
                profile.supports_line_in()
                    && profile.buttons
                    && profile.interrupt_toggle_fixed
                    && profile.smooth_brightness
            }
            Self::Stock => profile.firmware == Firmware::Stock,
        }
    }

    pub(crate) fn permits(self, profile: &Profile) -> bool {
        match self {
            Self::Rgb => matches!(
                profile.firmware,
                Firmware::Stock | Firmware::Rgb14 | Firmware::RgbZones
            ),
            Self::RgbZones => {
                profile.current() && (!profile.supports_line_in() || profile.interrupt_toggle_fixed)
            }
            Self::RgbZonesCbtn => {
                profile.current() && profile.buttons && !profile.interrupt_toggle_fixed
            }
            Self::RgbZonesCbtnSmooth => {
                profile.current() && profile.buttons && !profile.smooth_brightness
            }
            Self::Stock => profile.supports_rgb(),
        }
    }

    pub(crate) fn permits_recovery(self) -> bool {
        // LIN2 and smooth LIN2 are full, hash-verified code/constant images.
        // They can complete an interrupted installation on the associated port.
        matches!(
            self,
            Self::Rgb | Self::RgbZonesCbtn | Self::RgbZonesCbtnSmooth | Self::Stock
        )
    }
}

pub struct Package {
    data: Vec<u8>,
    metadata: [u8; 256],
    code_start: usize,
    const_start: usize,
    pub target: Target,
}

fn u32_at(data: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(
        data[pos..pos + 4]
            .try_into()
            .expect("validated MVA offsets"),
    )
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn put_u32(data: &mut [u8], pos: usize, value: u32) {
    data[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
}

fn apply_xor(data: &mut [u8], patch: &[(usize, &[u8])]) -> Result<()> {
    for &(offset, delta) in patch {
        let end = offset
            .checked_add(delta.len())
            .ok_or_else(|| error("Smooth firmware patch offset overflow"))?;
        let bytes = data
            .get_mut(offset..end)
            .ok_or_else(|| error("Smooth firmware patch is outside the image"))?;
        for (byte, xor) in bytes.iter_mut().zip(delta) {
            *byte ^= xor;
        }
    }
    Ok(())
}

impl Package {
    pub fn open(target: Target, path: Option<&Path>) -> Result<Self> {
        let raw = if let Some(path) = path {
            let file = File::open(path)?;
            let mut data = Vec::new();
            file.take(MAX_DOWNLOAD as u64 + 1).read_to_end(&mut data)?;
            data
        } else {
            let url = match target {
                Target::Rgb => RGB_URL,
                Target::RgbZones => RGB_ZONES_LIN1_URL,
                Target::RgbZonesCbtn | Target::RgbZonesCbtnSmooth => RGB_ZONES_LIN2_URL,
                Target::Stock => STOCK_URL,
            };
            download(url, MAX_DOWNLOAD)?
        };
        if raw.len() > MAX_DOWNLOAD {
            return Err(error("Firmware download exceeded the expected size"));
        }
        let data = if raw.starts_with(b"PK\x03\x04") {
            Self::unzip(target, raw)?
        } else {
            raw
        };
        let data = if target == Target::RgbZonesCbtnSmooth
            && hash(&data) == Target::RgbZonesCbtn.sha256()
        {
            // The existing release supplies the verified LIN2 base. Apply the
            // deterministic delta locally, then validate the smooth SHA/CRC.
            let mut patched = Self::validate(Target::RgbZonesCbtn, data)?.data;
            apply_xor(&mut patched, smooth_lin2_patch::LIN2_XOR)?;
            patched
        } else {
            data
        };
        Self::validate(target, data)
    }

    fn unzip(target: Target, raw: Vec<u8>) -> Result<Vec<u8>> {
        let mut archive = zip::ZipArchive::new(Cursor::new(raw))
            .map_err(|e| error(format!("Invalid ZIP: {e}")))?;
        if archive.len() > 128 {
            return Err(error("Unexpected firmware archive layout"));
        }
        for index in 0..archive.len() {
            let file = archive
                .by_index(index)
                .map_err(|e| error(format!("Could not open ZIP entry: {e}")))?;
            if file.is_file()
                && file.size() == MVA_LEN as u64
                && file.name().to_lowercase().ends_with(".mva")
            {
                let mut data = Vec::with_capacity(MVA_LEN);
                file.take(MVA_LEN as u64 + 1).read_to_end(&mut data)?;
                if hash(&data) == target.sha256() {
                    return Ok(data);
                }
            }
        }
        Err(error(format!(
            "The ZIP does not contain the verified {} image",
            target.label()
        )))
    }

    pub fn validate(target: Target, data: Vec<u8>) -> Result<Self> {
        if data.len() != MVA_LEN || hash(&data) != target.sha256() {
            return Err(error(format!(
                "Image size or SHA-256 does not match {}",
                target.label()
            )));
        }
        let end = MVA_LEN - 4;
        if !data.starts_with(b"MV\xb1\x58\x04")
            || data[end..end + 2] != target.crc().to_le_bytes()
            || data[end + 2..] != [0, 0]
            || Crc::<u16>::new(&CRC_16_XMODEM).checksum(&data[..end]) != target.crc()
        {
            return Err(error("Unexpected MVA target header or CRC16"));
        }
        let mut offset = 5;
        let (mut code, mut constants) = ((0, 0), (0, 0));
        for kind in [1, 3, 2, 4] {
            if offset + 5 > end || data[offset] != kind {
                return Err(error("Unexpected MVA record order"));
            }
            let size = u32_at(&data, offset + 1) as usize;
            if (matches!(kind, 2 | 4) && size < 4) || size > end - offset - 5 {
                return Err(error("Invalid MVA record size"));
            }
            match kind {
                2 => code = (offset + 9, size),
                4 => constants = (offset + 9, size),
                _ => (),
            }
            offset += 5 + size;
        }
        if offset != end || (code, constants) != ((1551, 1262620), (1264176, 462645)) {
            return Err(error("Unexpected layout for the approved SC3 image"));
        }
        let (code, code_size) = code;
        let (constants, const_size) = constants;
        if u32_at(&data, code - 4) != 0
            || u32_at(&data, constants - 4) != 0x135000
            || u32_at(&data, code + 0xb0) != 0x135000
            || u32_at(&data, code + 0xd8) != 0x1c8000
            || u32_at(&data, code + 0xe0) & 0xffffff != 0xf0e0
        {
            return Err(error("Unexpected SC3 flash address layout"));
        }

        let mut metadata = usb::padded(b"cxxx");
        put_u32(&mut metadata, 8, (code_size - 4 - 0x10000) as u32);
        put_u32(&mut metadata, 12, (const_size - 4) as u32);
        put_u32(&mut metadata, 16, u32_at(&data, code + 0xb0));
        metadata[20] = data[code + 0xff];
        metadata[24..28].copy_from_slice(&data[code + 0x100b8..code + 0x100bc]);
        metadata[28] = b'y';
        put_u32(&mut metadata, 32, u32_at(&data, code + 0xe0) & 0xffffff);
        put_u32(&mut metadata, 36, u32_at(&data, code + 0xbc));
        put_u32(&mut metadata, 44, u32_at(&data, code + 0xd8));
        metadata[48..52].copy_from_slice(&data[0x106db..0x106df]);
        metadata[52..54].copy_from_slice(&[2, 4]);
        Ok(Self {
            data,
            metadata,
            code_start: code + 0x10000,
            const_start: constants,
            target,
        })
    }

    fn boot_request(&self) -> [u8; 8] {
        let mut report = [0xaa, 0, 0, 0, 0, 0x9a, 0x75, 0xc0];
        report[1..5].copy_from_slice(&self.metadata[24..28]);
        report
    }

    pub fn summary(&self) -> String {
        format!(
            "{} · SHA-256 {} · {} code + {} const sectors",
            self.target.label(),
            self.target.sha256(),
            CODE_LEN.div_ceil(SECTOR),
            CONST_LEN.div_ceil(SECTOR)
        )
    }
}

pub fn download(url: &str, max_bytes: usize) -> Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    let mut command = Command::new("curl");
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot")
            .ok_or_else(|| error("Windows system directory is unavailable"))?;
        let mut command = Command::new(std::path::PathBuf::from(root).join("System32/curl.exe"));
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        command
    };
    let result = command
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "12",
            "--max-time",
            "90",
            "--max-filesize",
        ])
        .arg(max_bytes.to_string())
        .args(["--", url])
        .output()?;
    if !result.status.success() || result.stdout.len() > max_bytes {
        return Err(error(format!(
            "Download failed: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    Ok(result.stdout)
}

pub trait Adapter {
    fn on_port(&mut self, port: &str) -> Result<Option<Device>>;
    fn open(&mut self, device: &Device) -> Result<Box<dyn Reports>>;
    fn has_buttons(&mut self, device: &Device) -> bool;
    fn delay(&mut self, duration: Duration);
}

pub struct System;

impl Adapter for System {
    fn on_port(&mut self, port: &str) -> Result<Option<Device>> {
        let mut devices = usb::discover()
            .into_iter()
            .filter(|device| device.port == port);
        let selected = devices.next();
        if devices.next().is_some() {
            return Err(error(
                "More than one HID candidate on the selected SC3 port",
            ));
        }
        Ok(selected)
    }

    fn open(&mut self, device: &Device) -> Result<Box<dyn Reports>> {
        Ok(Box::new(usb::Connection::open(device)?))
    }

    fn has_buttons(&mut self, device: &Device) -> bool {
        usb::has_cbtn_descriptor(device)
    }

    fn delay(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Progress {
    pub percent: u8,
    pub detail: String,
}

fn update(progress: &mut impl FnMut(Progress), percent: u8, detail: impl Into<String>) {
    progress(Progress {
        percent,
        detail: detail.into(),
    });
}

fn wait_for(io: &mut impl Adapter, before: &Device, kind: Kind, seconds: usize) -> Result<Device> {
    let mut disconnected = false;
    for _ in 0..seconds * 4 {
        if let Some(device) = io.on_port(&before.port)? {
            if device.kind == kind && (disconnected || !device.same_connection(before)) {
                return Ok(device);
            }
        } else {
            // Windows can reuse the same HID path after FlashBoot restarts.
            disconnected = true;
        }
        io.delay(Duration::from_millis(250));
    }
    Err(error(format!(
        "SC3 did not return to {kind:?} mode on the original USB port"
    )))
}

/// Execute one validated update on a selected physical port. A recovery-mode
/// start is supplied only after the app matches it to its saved SC3 port.
pub fn flash(
    io: &mut impl Adapter,
    selected: &Device,
    package: &Package,
    mut progress: impl FnMut(Progress),
) -> Result<Profile> {
    update(&mut progress, 2, "Validating SC3 and firmware");
    let current = io
        .on_port(&selected.port)?
        .filter(|d| d.same_connection(selected))
        .ok_or_else(|| error("The selected SC3 was disconnected before the update"))?;
    let mut boot = if current.kind == Kind::Normal {
        let mut normal = io.open(&current)?;
        let profile = usb::probe(&mut *normal, io.has_buttons(&current))?;
        if package.target.matches(&profile) {
            update(&mut progress, 100, "Firmware is already up to date");
            return Ok(profile);
        }
        if !package.target.permits(&profile) {
            return Err(error(
                "The current firmware is not a supported starting point",
            ));
        }
        update(&mut progress, 4, "Entering SC3 update mode");
        normal.set_feature(&package.boot_request())?;
        if normal.get_feature()? != BOOT_ACK {
            return Err(error("FlashBoot entry acknowledgement did not match"));
        }
        drop(normal);
        wait_for(io, &current, Kind::Boot, 15)?
    } else if package.target.permits_recovery() {
        current
    } else {
        return Err(error(
            "Restore RGB+ 1.5 before installing RGB Zones from normal mode",
        ));
    };

    for session in 1..=2 {
        let mut link = io.open(&boot)?;
        let full = boot_session(io, &mut *link, package, session, &mut progress)?;
        drop(link);
        if !full {
            if session == 2 {
                return Err(error(
                    "The bootloader did not select code and constants in two sessions",
                ));
            }
            update(
                &mut progress,
                45,
                "First stage complete; waiting for FlashBoot",
            );
            boot = wait_for(io, &boot, Kind::Boot, 15)?;
            continue;
        }
        update(&mut progress, 98, "Waiting for the SC3 to restart");
        let normal = wait_for(io, &boot, Kind::Normal, 30)?;
        let mut detail = String::new();
        for _ in 0..4 {
            let result = io
                .open(&normal)
                .and_then(|mut connection| usb::probe(&mut *connection, io.has_buttons(&normal)));
            match result {
                Ok(profile) if package.target.matches(&profile) => {
                    update(
                        &mut progress,
                        100,
                        format!("{} verified on the SC3", package.target.label()),
                    );
                    return Ok(profile);
                }
                Ok(profile) => detail = format!("unexpected profile {profile:?}"),
                Err(err) => detail = usb::friendly(&err),
            }
            io.delay(Duration::from_millis(350));
        }
        return Err(error(format!(
            "Firmware verification failed after reconnect: {detail}"
        )));
    }
    Err(error("SC3 update did not finish"))
}

fn boot_session(
    io: &mut impl Adapter,
    link: &mut dyn Reports,
    package: &Package,
    session: usize,
    progress: &mut impl FnMut(Progress),
) -> Result<bool> {
    let (low, high) = if session == 1 { (6, 97) } else { (48, 97) };
    update(
        progress,
        low,
        format!("FlashBoot stage {session}: erasing application regions"),
    );
    link.output(&usb::padded(b"chiperas"), IO_TIMEOUT)
        .map_err(|err| error(format!("FlashBoot stage {session}: erase command: {err}")))?;
    let (mut previous, mut no_status, mut erased) = (0, 0, false);
    for attempt in 0..ERASE_POLLS {
        match link.input(ERASE_TIMEOUT) {
            Ok(reply) => {
                if reply.len() != 256
                    || !reply.starts_with(b"\x00\x00\x20\x00eras")
                    || reply[9] != 30
                    || reply[10..].iter().any(|b| *b != 0)
                    || reply[8] <= previous
                    || reply[8] > 30
                {
                    return Err(error("Invalid or stale erase status"));
                }
                previous = reply[8];
                update(
                    progress,
                    low,
                    format!("FlashBoot stage {session}: erasing {previous}/30"),
                );
                if previous == 30 {
                    erased = true;
                    break;
                }
            }
            // Both transports classify a device's missing erase status as USB I/O.
            // Only tolerate it after real progress, through the entire polling
            // window, and still require exact, fresh metadata below.
            Err(Error::Usb(usb::UsbError::Io | usb::UsbError::Pipe | usb::UsbError::Timeout))
                if previous > 0 =>
            {
                no_status += 1
            }
            Err(err) => {
                return Err(error(format!(
                    "FlashBoot stage {session}: erase status poll {}: {err}",
                    attempt + 1
                )))
            }
        }
        if attempt + 1 < ERASE_POLLS {
            io.delay(Duration::from_millis(500));
        }
    }
    if !erased && !(previous > 0 && no_status > 0) {
        return Err(error("The bootloader did not confirm erasure"));
    }
    io.delay(Duration::from_secs(1));

    update(
        progress,
        low,
        format!("FlashBoot stage {session}: sending firmware metadata"),
    );
    link.output(&package.metadata, IO_TIMEOUT)
        .map_err(|err| error(format!("FlashBoot stage {session}: metadata write: {err}")))?;
    let selection = link
        .input(IO_TIMEOUT)
        .map_err(|err| error(format!("FlashBoot stage {session}: metadata reply: {err}")))?;
    let full = match selection.get(8..13) {
        Some(b"\xff\x55\xff\xff\xff") => false,
        Some(b"\x55\x55\xff\xff\xff") => true,
        _ => {
            return Err(error(
                "The bootloader selected unexpected firmware sections",
            ))
        }
    };
    let mut previous = package.metadata;
    previous[8..13].copy_from_slice(&selection[8..13]);
    if selection != previous {
        return Err(error("The firmware metadata acknowledgement did not match"));
    }
    if session == 2 && !full {
        return Err(error(
            "FlashBoot did not select code and constants in the second session",
        ));
    }

    let high = if full { high } else { 44 };
    let sections = [
        (b"codedata", package.code_start, CODE_LEN),
        (b"constdat", package.const_start, CONST_LEN),
    ];
    let sections = if full { &sections[..] } else { &sections[1..] };
    let total: usize = sections
        .iter()
        .map(|(_, _, len)| len.div_ceil(SECTOR))
        .sum();
    let mut done = 0;
    for (command, start, len) in sections {
        let mut prepare = usb::padded(*command);
        prepare[8..].copy_from_slice(&previous[8..]);
        let label = std::str::from_utf8(*command).expect("ASCII section name");
        update(
            progress,
            low + ((high - low) as usize * done / total) as u8,
            format!("FlashBoot stage {session}: preparing {label}"),
        );
        link.output(&prepare, IO_TIMEOUT)
            .map_err(|err| error(format!("FlashBoot stage {session}: {label} prepare: {err}")))?;
        let sectors = len.div_ceil(SECTOR);
        io.delay(Duration::from_millis((sectors * 3) as u64));
        for sector in (1..sectors).chain(std::iter::once(0)) {
            let mut group = [0u8; SECTOR];
            let offset = start + sector * SECTOR;
            let bytes = &package.data[offset..(offset + SECTOR).min(package.data.len())];
            group[..bytes.len()].copy_from_slice(bytes);
            for (index, block) in group.as_chunks::<256>().0.iter().enumerate() {
                link.output(block, BLOCK_TIMEOUT).map_err(|err| {
                    error(format!(
                        "FlashBoot stage {session}: {label} sector {sector} block {index}: {err}"
                    ))
                })?;
            }
            previous.copy_from_slice(&group[..256]);
            previous[8] = 0x55;
            if link
                .input(IO_TIMEOUT)
                .map_err(|e| error(format!("{label} sector {sector}: {e}")))?
                != previous
            {
                return Err(error(format!(
                    "Wrong acknowledgement for {label} sector {sector}"
                )));
            }
            done += 1;
            if done % 4 == 0 || done == total {
                update(
                    progress,
                    low + ((high - low) as usize * done / total) as u8,
                    format!("FlashBoot stage {session}: {label} · {done}/{total} sectors"),
                );
            }
        }
    }
    let mut final_report = usb::padded(b"upinfo");
    final_report[6..8].copy_from_slice(&previous[6..8]);
    final_report[8..10].copy_from_slice(b"ok");
    final_report[10..].copy_from_slice(&previous[10..]);
    let start = Instant::now();
    match link.output(&final_report, IO_TIMEOUT) {
        Ok(()) => Ok(full),
        // "upinfo" can disconnect before the status stage. A subsequent
        // re-enumeration and a verified profile, not this error, prove success.
        Err(Error::Usb(usb::UsbError::NoDevice | usb::UsbError::Io | usb::UsbError::Pipe))
            if start.elapsed() <= Duration::from_millis(250) =>
        {
            Ok(full)
        }
        Err(err) => Err(err),
    }
}
