//! USB transport for the normal SC3 and its MVsilicon FlashBoot. Protocol
//! reference: wopln/FIFINE-SC3-RGB-Plus v2.5.2 (HidTransport / FirmwareService).

use crate::{
    error,
    lighting::{LightingFrame, ZoneColors, ZONE_COUNT},
    Error, Result,
};
#[cfg(target_os = "linux")]
use rusb::{
    Context, DeviceHandle, Direction, GlobalContext, Recipient, RequestType, TransferType,
    UsbContext,
};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::io::ErrorKind;
#[cfg(target_os = "linux")]
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
    path::Path,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

#[cfg(windows)]
#[path = "usb_windows.rs"]
mod windows_transport;
#[cfg(windows)]
pub use windows_transport::{discover, has_cbtn_descriptor, ButtonEndpoint, Buttons, Connection};

#[derive(Debug, thiserror::Error)]
pub enum UsbError {
    #[error("Access denied")]
    Access,
    #[error("Device busy")]
    Busy,
    #[error("Device disconnected")]
    NoDevice,
    #[error("Input/output error")]
    Io,
    #[error("Transfer interrupted")]
    Interrupted,
    #[error("Transfer timed out")]
    Timeout,
    #[error("Transfer stalled")]
    Pipe,
    #[error("{0}")]
    Other(String),
}

pub const NORMAL: (u16, u16) = (0x3142, 0x0c33);
pub const BOOT: (u16, u16) = (0x0000, 0x2244);
const VERSION_REPLY: &[u8] = b"\xa5\x5a\x00\x07\x31\x00\x01\x01\x01\x21\x05\x16";
const STOCK_REPLY: &[u8] = b"\xa5\x5a\xfc\x05\xff\x01\x02\x03\x04\x16";
const CONTROL_TIMEOUT: Duration = Duration::from_millis(250);
#[cfg(target_os = "linux")]
const CBTN_INTERFACE: u8 = 3;
#[cfg(target_os = "linux")]
const CBTN_ENDPOINT: u8 = 0x81;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Normal,
    Boot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Device {
    pub kind: Kind,
    pub port: String,
    pub bus: u8,
    pub address: u8,
    pub manufacturer: String,
    pub product: String,
    pub serial: String,
    pub revision: String,
    #[serde(skip)]
    pub(crate) native_path: PathBuf,
    #[serde(skip)]
    pub(crate) generation: u64,
}

impl Device {
    pub fn same_connection(&self, other: &Self) -> bool {
        (
            self.kind,
            &self.port,
            self.bus,
            self.address,
            &self.native_path,
            self.generation,
        ) == (
            other.kind,
            &other.port,
            other.bus,
            other.address,
            &other.native_path,
            other.generation,
        )
    }

    pub fn usb_path(&self) -> PathBuf {
        #[cfg(windows)]
        return self.native_path.clone();
        #[cfg(target_os = "linux")]
        PathBuf::from(format!("/dev/bus/usb/{:03}/{:03}", self.bus, self.address))
    }
}

#[cfg(target_os = "linux")]
fn read_value(path: &Path, file: &str) -> String {
    fs::read_to_string(path.join(file)).map_or_else(|_| String::new(), |s| s.trim().to_owned())
}

#[cfg(target_os = "linux")]
pub fn discover() -> Vec<Device> {
    let Some(entries) = fs::read_dir("/sys/bus/usb/devices").ok() else {
        return Vec::new();
    };
    let mut devices: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = fs::canonicalize(entry.path()).ok()?;
            let vid = u16::from_str_radix(&read_value(&path, "idVendor"), 16).ok()?;
            let pid = u16::from_str_radix(&read_value(&path, "idProduct"), 16).ok()?;
            let kind = match (vid, pid) {
                NORMAL => Kind::Normal,
                BOOT => Kind::Boot,
                _ => return None,
            };
            Some(Device {
                kind,
                port: path.to_string_lossy().into_owned(),
                bus: read_value(&path, "busnum").parse().ok()?,
                address: read_value(&path, "devnum").parse().ok()?,
                manufacturer: read_value(&path, "manufacturer"),
                product: read_value(&path, "product"),
                serial: read_value(&path, "serial"),
                revision: read_value(&path, "bcdDevice"),
                native_path: path,
                generation: 0,
            })
        })
        .collect();
    devices.sort_by(|a, b| a.port.cmp(&b.port));
    devices
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Firmware {
    Stock,
    Rgb14,
    Rgb15,
    RgbZones,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum LineInRoute {
    #[default]
    Both = 0,
    Headphones = 1,
    UsbMic = 2,
}

#[derive(Clone, Debug, Serialize)]
pub struct Profile {
    pub firmware: Firmware,
    pub cbtn: u8,
    pub buttons: bool,
    pub line_in_route: Option<LineInRoute>,
    pub interrupt_toggle_fixed: bool,
    pub smooth_brightness: bool,
}

impl Profile {
    pub fn supports_rgb(&self) -> bool {
        matches!(
            self.firmware,
            Firmware::Rgb14 | Firmware::Rgb15 | Firmware::RgbZones
        )
    }

    pub fn current(&self) -> bool {
        matches!(self.firmware, Firmware::Rgb15 | Firmware::RgbZones) && self.cbtn == 4
    }

    pub fn supports_zones(&self) -> bool {
        self.firmware == Firmware::RgbZones && self.current()
    }

    pub fn supports_line_in(&self) -> bool {
        self.supports_zones() && self.line_in_route.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub application: Option<(u16, u16)>,
    pub input_bits: u32,
    pub output_bits: u32,
    pub feature_bits: u32,
    pub numbered: bool,
}

pub fn hid_layout(mut descriptor: &[u8]) -> Result<Layout> {
    let (mut page, mut usage, mut size, mut count) = (0, None, 0u32, 0u32);
    let mut layout = Layout::default();
    while let Some((&prefix, rest)) = descriptor.split_first() {
        let len = [0, 1, 2, 4][usize::from(prefix & 3)];
        let tag = prefix & 0xfc;
        if prefix == 0xfe || matches!(tag, 0xa4 | 0xb4) || rest.len() < len {
            return Err(error("Unsupported HID report descriptor"));
        }
        let mut data = [0u8; 4];
        data[..len].copy_from_slice(&rest[..len]);
        let value = u32::from_le_bytes(data);
        let bits = || count.saturating_mul(size);
        match tag {
            0x04 => page = value as u16,
            0x08 => {
                usage = Some((
                    if len == 4 { (value >> 16) as u16 } else { page },
                    value as u16,
                ))
            }
            0xa0 if value == 1 && layout.application.is_none() => layout.application = usage,
            0x74 => size = value,
            0x94 => count = value,
            0x84 => layout.numbered = true,
            0x80 => layout.input_bits = layout.input_bits.saturating_add(bits()),
            0x90 => layout.output_bits = layout.output_bits.saturating_add(bits()),
            0xb0 => layout.feature_bits = layout.feature_bits.saturating_add(bits()),
            _ => (),
        }
        descriptor = &rest[len..];
    }
    Ok(layout)
}

#[cfg(target_os = "linux")]
fn cbtn_layout(layout: Layout) -> bool {
    layout.application == Some((0x00ff, 1))
        && layout.input_bits == 8
        && layout.output_bits == 0
        && layout.feature_bits == 0
        && !layout.numbered
}

#[cfg(target_os = "linux")]
fn find_hidraw(device: &Device) -> Option<(PathBuf, Layout)> {
    fs::read_dir("/sys/class/hidraw")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let parent = fs::canonicalize(entry.path().join("device")).ok()?;
            let interface = parent.parent()?;
            if interface.parent()? != device.native_path
                || read_value(interface, "bInterfaceNumber") != "03"
            {
                return None;
            }
            let layout = hid_layout(&fs::read(parent.join("report_descriptor")).ok()?).ok()?;
            Some((Path::new("/dev").join(entry.file_name()), layout))
        })
}

#[cfg(target_os = "linux")]
pub fn has_cbtn_descriptor(device: &Device) -> bool {
    find_hidraw(device).is_some_and(|(_, layout)| cbtn_layout(layout))
}

pub trait Reports {
    fn output(&mut self, payload: &[u8; 256], timeout: Duration) -> Result<()>;
    fn input(&mut self, timeout: Duration) -> Result<Vec<u8>>;
    fn set_feature(&mut self, payload: &[u8; 8]) -> Result<()>;
    fn get_feature(&mut self) -> Result<Vec<u8>>;
}

#[cfg(target_os = "linux")]
pub struct Connection {
    handle: DeviceHandle<GlobalContext>,
    iface: u8,
    input_len: usize,
    detached: bool,
    kind: Kind,
}

#[cfg(target_os = "linux")]
impl Connection {
    pub fn open(expected: &Device) -> Result<Self> {
        let ids = match expected.kind {
            Kind::Normal => NORMAL,
            Kind::Boot => BOOT,
        };
        if expected.kind == Kind::Normal
            && (
                &*expected.manufacturer,
                &*expected.product,
                &*expected.serial,
                &*expected.revision,
            ) != ("MV-SILICON", "fifine SC3", "20190808", "0100")
        {
            return Err(error("Unsupported FIFINE SC3 USB profile"));
        }
        if !discover().iter().any(|d| d.same_connection(expected)) {
            return Err(error("The selected USB device was disconnected"));
        }
        let device = rusb::devices()?
            .iter()
            .find(|dev| {
                dev.bus_number() == expected.bus
                    && dev.address() == expected.address
                    && dev
                        .device_descriptor()
                        .is_ok_and(|d| (d.vendor_id(), d.product_id()) == ids)
            })
            .ok_or_else(|| error("The selected USB device is no longer present"))?;
        let config = device.active_config_descriptor()?;
        let hid_interfaces: Vec<_> = config
            .interfaces()
            .flat_map(|iface| iface.descriptors())
            .filter(|alt| alt.setting_number() == 0 && alt.class_code() == 3)
            .map(|alt| alt.interface_number())
            .collect();
        let iface = match expected.kind {
            Kind::Normal if hid_interfaces.contains(&4) => 4,
            Kind::Boot if config.num_interfaces() == 1 && hid_interfaces.len() == 1 => {
                hid_interfaces[0]
            }
            _ => {
                return Err(error(
                    "The device does not expose the expected HID interface",
                ))
            }
        };
        let handle = device.open()?;
        // Interface 4 is normally not bound in Linux. Only FlashBoot can have
        // usbhid detached here; the normal audio interfaces are never claimed.
        let mut detached = false;
        if expected.kind == Kind::Boot && handle.kernel_driver_active(iface)? {
            handle.detach_kernel_driver(iface)?;
            detached = true;
        }
        if let Err(err) = handle.claim_interface(iface) {
            if detached {
                let _ = handle.attach_kernel_driver(iface);
            }
            return Err(err.into());
        }
        let mut connection = Self {
            handle,
            iface,
            input_len: 0,
            detached,
            kind: expected.kind,
        };
        let mut descriptor = [0; 255];
        let len = connection.handle.read_control(
            rusb::request_type(Direction::In, RequestType::Standard, Recipient::Interface),
            0x06,
            0x2200,
            u16::from(iface),
            &mut descriptor,
            CONTROL_TIMEOUT,
        )?;
        let report = hid_layout(&descriptor[..len])?;
        let valid = !report.numbered
            && report.output_bits == 2048
            && match expected.kind {
                Kind::Normal => {
                    report.application == Some((0xff00, 0x55aa))
                        && matches!(report.input_bits, 2048 | 504)
                        && report.feature_bits == 64
                }
                Kind::Boot => report.input_bits == 2048 && report.application.is_some(),
            };
        if !valid {
            return Err(error(format!("Unexpected USB report layout: {report:?}")));
        }
        connection.input_len = (report.input_bits / 8) as usize;
        Ok(connection)
    }

    fn write_report(&self, kind: u16, payload: &[u8], timeout: Duration) -> Result<()> {
        let len = self.handle.write_control(
            rusb::request_type(Direction::Out, RequestType::Class, Recipient::Interface),
            0x09,
            kind,
            u16::from(self.iface),
            payload,
            timeout,
        )?;
        if len != payload.len() {
            return Err(error(format!(
                "Short USB output report ({len}/{})",
                payload.len()
            )));
        }
        Ok(())
    }

    fn read_report(&self, kind: u16, size: usize, timeout: Duration) -> Result<Vec<u8>> {
        let mut data = vec![0; size];
        let len = self.handle.read_control(
            rusb::request_type(Direction::In, RequestType::Class, Recipient::Interface),
            0x01,
            kind,
            u16::from(self.iface),
            &mut data,
            timeout,
        )?;
        data.truncate(len);
        Ok(data)
    }
}

#[cfg(target_os = "linux")]
impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(self.iface);
        if self.detached {
            let _ = self.handle.attach_kernel_driver(self.iface);
        }
    }
}

#[cfg(target_os = "linux")]
impl Reports for Connection {
    fn output(&mut self, payload: &[u8; 256], timeout: Duration) -> Result<()> {
        self.write_report(0x0200, payload, timeout)
    }

    fn input(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        self.read_report(0x0100, self.input_len, timeout)
    }

    fn set_feature(&mut self, payload: &[u8; 8]) -> Result<()> {
        if self.kind != Kind::Normal {
            return Err(error("FlashBoot entry is only valid in normal mode"));
        }
        self.write_report(0x0300, payload, Duration::from_secs(2))
    }

    fn get_feature(&mut self) -> Result<Vec<u8>> {
        if self.kind != Kind::Normal {
            return Err(error("FlashBoot entry is only valid in normal mode"));
        }
        self.read_report(0x0300, 8, Duration::from_secs(2))
    }
}

pub fn padded(prefix: &[u8]) -> [u8; 256] {
    let mut report = [0; 256];
    report[..prefix.len()].copy_from_slice(prefix);
    report
}

fn is_padded(reply: &[u8], expected: &[u8]) -> bool {
    reply
        .strip_prefix(expected)
        .is_some_and(|tail| tail.iter().all(|b| *b == 0))
}

fn query(
    connection: &mut dyn Reports,
    prefix: &[u8],
    matches: impl Fn(&[u8]) -> bool,
) -> Result<Option<Vec<u8>>> {
    for _ in 0..3 {
        connection.output(&padded(prefix), CONTROL_TIMEOUT)?;
        thread::sleep(Duration::from_millis(10));
        match connection.input(CONTROL_TIMEOUT) {
            Ok(reply) if matches(&reply) => return Ok(Some(reply)),
            Ok(_) | Err(Error::Usb(UsbError::Timeout | UsbError::Pipe)) => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(None)
}

fn line_in_reply(reply: &[u8]) -> Option<LineInRoute> {
    if !reply.starts_with(b"SC3R\x11\x15\x01\x00")
        || reply.get(0x10..0x15) != Some(b"CBTN\x04")
        || !matches!(
            reply.get(0x1c..0x24),
            Some(b"RZ12LIN1" | b"RZ12LIN2" | b"RZ12S104")
        )
    {
        return None;
    }
    match *reply.get(0x24)? {
        0 => Some(LineInRoute::Both),
        1 => Some(LineInRoute::Headphones),
        2 => Some(LineInRoute::UsbMic),
        _ => None,
    }
}

pub fn probe(connection: &mut dyn Reports, event_descriptor: bool) -> Result<Profile> {
    if query(connection, b"\xa5\x5a\x00\x00\x16", |r| {
        is_padded(r, VERSION_REPLY)
    })?
    .is_none()
    {
        return Err(error(
            "The SC3 DSP version did not match the validated V22 profile",
        ));
    }
    let rgb = query(connection, b"\xa5\x5a\xfc\x01\x02\x16", |r| {
        r.starts_with(b"SC3R")
    })?;
    let line_in_route = rgb.as_deref().and_then(line_in_reply);
    let marker = rgb.as_deref().and_then(|reply| reply.get(0x20..0x24));
    let smooth_brightness = line_in_route.is_some() && marker == Some(b"S104");
    let interrupt_toggle_fixed =
        line_in_route.is_some() && matches!(marker, Some(b"LIN2" | b"S104"));
    let (firmware, cbtn) = if let Some(reply) = rgb {
        let kind = match reply.get(..8) {
            Some(b"SC3R\x11\x14\x01\x00") => Firmware::Rgb14,
            Some(b"SC3R\x11\x15\x01\x00") => match reply.get(0x1c..0x20) {
                Some(b"RZ12") => Firmware::RgbZones,
                Some(b"\0\0\0\0") => Firmware::Rgb15,
                // A short reply or an unknown extension cannot attest the regular build.
                _ => Firmware::Unknown,
            },
            _ => Firmware::Unknown,
        };
        let cbtn = match reply.get(16..21) {
            Some([b'C', b'B', b'T', b'N', version]) => *version,
            _ => 0,
        };
        (kind, cbtn)
    } else if query(connection, b"\xa5\x5a\xfc\x00\x16", |r| {
        is_padded(r, STOCK_REPLY)
    })?
    .is_some()
    {
        (Firmware::Stock, 0)
    } else {
        (Firmware::Unknown, 0)
    };
    let mut profile = Profile {
        firmware,
        cbtn,
        buttons: false,
        line_in_route,
        interrupt_toggle_fixed,
        smooth_brightness,
    };
    profile.buttons = profile.current() && event_descriptor;
    Ok(profile)
}

pub(crate) fn set_line_in_route(connection: &mut dyn Reports, route: LineInRoute) -> Result<()> {
    connection.output(
        &padded(&[0xa5, 0x5a, 0xfc, 2, 6, route as u8, 0x16]),
        CONTROL_TIMEOUT,
    )?;
    // A successful write only acknowledges USB delivery, not the audio route.
    thread::sleep(Duration::from_millis(10));
    if query(connection, b"\xa5\x5a\xfc\x01\x02\x16", |reply| {
        line_in_reply(reply) == Some(route)
    })?
    .is_none()
    {
        return Err(error("SC3 did not confirm the Line In route"));
    }
    Ok(())
}

pub fn write_color(connection: &mut dyn Reports, [r, g, b]: [u8; 3]) -> Result<()> {
    // The mixer consumes R, B, G, while the UI and presets use RGB.
    connection.output(
        &padded(&[0xa5, 0x5a, 0xfc, 4, 1, r, b, g, 0x16]),
        CONTROL_TIMEOUT,
    )
}

pub(crate) fn write_zone_colors(connection: &mut dyn Reports, colors: &ZoneColors) -> Result<()> {
    // RGB Zones in docs/rgb-zones.md: a single frame in the mixer's R, B, G order.
    let end = 5 + 3 * ZONE_COUNT;
    let mut report = padded(&[0xa5, 0x5a, 0xfc, (3 * ZONE_COUNT + 1) as u8, 5]);
    for (slot, &[r, g, b]) in report[5..end].as_chunks_mut::<3>().0.iter_mut().zip(colors) {
        *slot = [r, b, g];
    }
    report[end] = 0x16;
    connection.output(&report, CONTROL_TIMEOUT)
}

pub(crate) fn write_lighting(connection: &mut dyn Reports, frame: LightingFrame) -> Result<()> {
    match frame {
        LightingFrame::Global(color) => write_color(connection, color),
        LightingFrame::Zones(colors) => write_zone_colors(connection, &colors),
    }
}

pub fn default_lighting(connection: &mut dyn Reports) -> Result<()> {
    connection.output(&padded(b"\xa5\x5a\xfc\x01\x00\x16"), CONTROL_TIMEOUT)
}

pub fn shortcut_mode(connection: &mut dyn Reports, enabled: bool) -> Result<()> {
    let mode = if enabled { 3 } else { 4 };
    connection.output(&padded(&[0xa5, 0x5a, 0xfc, 1, mode, 0x16]), CONTROL_TIMEOUT)
}

pub fn verify_shortcut_mode(connection: &mut dyn Reports) -> Result<()> {
    // A successful SET_REPORT only acknowledges the transfer. Read back
    // RuntimeMode once at session setup (no FC/02 polling during use).
    let reply = query(connection, b"\xa5\x5a\xfc\x01\x02\x16", |reply| {
        reply.starts_with(b"SC3R\x11\x15\x01\x00")
            && reply.get(0x10..0x15) == Some(b"CBTN\x04")
            && reply.get(0x18) == Some(&1)
    })?;
    if reply.is_none() {
        return Err(error("SC3 did not confirm CBTN Shortcut Mode"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonStatus {
    pub counter: u16,
    pub button: Option<char>,
    pub enabled: bool,
}

impl ButtonStatus {
    fn parse(reply: &[u8]) -> Option<Self> {
        if !reply.starts_with(b"SC3R\x11\x15\x01\x00") || reply.get(0x10..0x15) != Some(b"CBTN\x04")
        {
            return None;
        }
        let enabled = match reply.get(0x18)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        Some(Self {
            counter: u16::from_le_bytes([reply[0x16], reply[0x17]]),
            button: decode_button(&reply[0x15..0x16]),
            enabled,
        })
    }
}

/// User-requested snapshot, never an event poll or a source of app launches.
/// Layout: upstream v2.5.2 Services/CustomButtons.cs, Sc3QueryReply.TryParse.
pub fn button_status(connection: &mut dyn Reports) -> Result<ButtonStatus> {
    connection.output(&padded(b"\xa5\x5a\xfc\x01\x02\x16"), CONTROL_TIMEOUT)?;
    thread::sleep(Duration::from_millis(10));
    let snapshot = ButtonStatus::parse(&connection.input(CONTROL_TIMEOUT)?)
        .ok_or_else(|| error("SC3 did not return a valid CBTN v4 button status"))?;
    crate::trace::record("button_status", || serde_json::json!(snapshot));
    Ok(snapshot)
}

/// The CBTN v4 firmware's endpoint-1 send routine sets CLRDATATOG / ISO
/// for every release. On Linux the first DATA0 can come through, but the
/// controller expects DATA1 next and drops subsequent DATA0 packets. Own
/// just MI_03 so its host toggle can be reset between completed transfers.
/// See docs/cbtn-linux.md for the investigated firmware build and evidence.
#[cfg(target_os = "linux")]
pub struct ButtonEndpoint {
    // `open_device_with_fd` borrows this file descriptor. Field drop order
    // keeps the usbfs File alive until after the libusb handle closes.
    handle: DeviceHandle<Context>,
    file: File,
    detached: bool,
    reset_data0: bool,
}

#[cfg(target_os = "linux")]
impl ButtonEndpoint {
    pub fn open(expected: &Device, profile: &Profile) -> Result<Self> {
        if expected.kind != Kind::Normal
            || !profile.current()
            || !discover()
                .iter()
                .any(|device| device.same_connection(expected))
        {
            return Err(error(
                "Direct button USB requires the verified RGB+ 1.5 CBTN v4 device",
            ));
        }
        let context = Context::new()?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(expected.usb_path())?;
        // The open File is owned by the returned endpoint for the entire
        // lifetime of the wrapped handle, including recovery and teardown.
        let handle = unsafe { context.open_device_with_fd(file.as_raw_fd())? };
        let device = handle.device();
        let descriptor = device.device_descriptor()?;
        if (descriptor.vendor_id(), descriptor.product_id()) != NORMAL
            || device.bus_number() != expected.bus
            || device.address() != expected.address
        {
            return Err(error(
                "The SC3 USB device changed while opening its button interface",
            ));
        }
        let config = device.active_config_descriptor()?;
        let button_endpoint = config
            .interfaces()
            .flat_map(|intf| intf.descriptors())
            .any(|intf| {
                intf.interface_number() == CBTN_INTERFACE
                    && intf.setting_number() == 0
                    && intf.class_code() == 3
                    && intf.num_endpoints() == 1
                    && intf.endpoint_descriptors().any(|ep| {
                        ep.address() == CBTN_ENDPOINT
                            && ep.transfer_type() == TransferType::Interrupt
                    })
            });
        if !button_endpoint {
            return Err(error(
                "The verified SC3 did not expose interrupt input 0x81 on MI_03",
            ));
        }
        let detached = handle.kernel_driver_active(CBTN_INTERFACE)?;
        if detached {
            // Refuse to detach any other driver, or the original consumer-HID
            // interface present on stock firmware, even on the same SC3.
            let hid_driver = fs::read_dir(&expected.native_path)?.flatten().any(|entry| {
                let path = entry.path();
                read_value(&path, "bInterfaceNumber") == "03"
                    && fs::read_link(path.join("driver"))
                        .is_ok_and(|target| target.ends_with("usbhid"))
            });
            if !hid_driver || !has_cbtn_descriptor(expected) {
                return Err(error("Waiting for the verified SC3 CBTN v4 HID interface"));
            }
            handle.detach_kernel_driver(CBTN_INTERFACE)?;
        }
        if let Err(err) = handle.claim_interface(CBTN_INTERFACE) {
            if detached {
                let _ = handle.attach_kernel_driver(CBTN_INTERFACE);
            }
            return Err(err.into());
        }
        let endpoint = Self {
            handle,
            file,
            detached,
            reset_data0: !profile.interrupt_toggle_fixed,
        };
        let mut report = [0; 255];
        let len = endpoint.handle.read_control(
            rusb::request_type(Direction::In, RequestType::Standard, Recipient::Interface),
            0x06,
            0x2200,
            u16::from(CBTN_INTERFACE),
            &mut report,
            CONTROL_TIMEOUT,
        )?;
        if !cbtn_layout(hid_layout(&report[..len])?) {
            return Err(error(
                "Unexpected report format on the SC3 button interface",
            ));
        }
        endpoint.reset_toggle()?;
        Ok(endpoint)
    }

    pub fn drain(&self) -> Result<()> {
        drain_releases(self)
    }

    pub fn listen(self) -> Result<DirectButtons> {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("sc3-cbtn-usb".into())
            .spawn(move || {
                let mut packet = [0; 64];
                while !stopped.load(Ordering::Relaxed) {
                    match rearmed_read(&self, &mut packet, Duration::from_millis(100)) {
                        Ok(Some(len)) => {
                            if let Some(button) = decode_button(&packet[..len]) {
                                if tx.send(Ok(button)).is_err() {
                                    break;
                                }
                            } else {
                                // SC3 may complete idle IN requests with a neutral
                                // packet. The next URB starts with DATA0; avoid
                                // cycling the host endpoint at the USB frame rate.
                                thread::sleep(Duration::from_millis(25));
                            }
                        }
                        Ok(None) => (),
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })?;
        Ok(DirectButtons {
            rx,
            stop,
            worker: Some(worker),
        })
    }
}

#[cfg(target_os = "linux")]
trait InterruptInput {
    fn read_packet(&self, data: &mut [u8], timeout: Duration) -> Result<Option<usize>>;
    fn reset_toggle(&self) -> Result<()>;
}

// xHCI requires the endpoint queue to be empty while resetting DATA0. Synchronous
// interrupt reads leave exactly that window; rearm before submitting the next URB.
#[cfg(target_os = "linux")]
fn rearmed_read(
    input: &impl InterruptInput,
    data: &mut [u8],
    timeout: Duration,
) -> Result<Option<usize>> {
    let read = input.read_packet(data, timeout)?;
    if read.is_some() {
        input.reset_toggle()?;
    }
    Ok(read)
}

#[cfg(target_os = "linux")]
fn drain_releases(input: &impl InterruptInput) -> Result<()> {
    let mut data = [0; 64];
    drain_button_events(|timeout| {
        rearmed_read(input, &mut data, timeout)
            .map(|read| read.map(|len| decode_button(&data[..len])))
    })
}

fn drain_button_events(
    mut read: impl FnMut(Duration) -> Result<Option<Option<char>>>,
) -> Result<()> {
    for _ in 0..64 {
        // Both transports can expose neutral packets. They end the old session
        // just like an idle timeout; requiring silence can prevent arming forever.
        if !matches!(read(Duration::from_millis(50))?, Some(Some(_))) {
            return Ok(());
        }
    }
    Err(error("The SC3 kept sending stale CUSTOM release events"))
}

#[cfg(target_os = "linux")]
impl InterruptInput for ButtonEndpoint {
    fn read_packet(&self, data: &mut [u8], timeout: Duration) -> Result<Option<usize>> {
        loop {
            return match self.handle.read_interrupt(CBTN_ENDPOINT, data, timeout) {
                Ok(len) => Ok(Some(len)),
                Err(rusb::Error::Timeout) => Ok(None),
                Err(rusb::Error::Interrupted) => continue,
                Err(err) => Err(err.into()),
            };
        }
    }

    fn reset_toggle(&self) -> Result<()> {
        // LIN2 preserves the peripheral toggle. Resetting only the host on that
        // firmware would discard every other report. Legacy CBTN keeps its fix.
        if !self.reset_data0 {
            return Ok(());
        }
        // Linux Mint x86-64 / generic ioctl ABI: _IOR('U', 3, unsigned int).
        // USBDEVFS_RESETEP is host-side only, not RESET_DEVICE or CLEAR_HALT.
        const RESET_EP: libc::c_ulong = 0x8004_5503;
        let endpoint = libc::c_uint::from(CBTN_ENDPOINT);
        // The same usbfs file owns MI_03 via libusb, and endpoint points to
        // the unsigned int the kernel reads synchronously during this ioctl.
        let result = unsafe { libc::ioctl(self.file.as_raw_fd(), RESET_EP as _, &endpoint) };
        if result < 0 {
            return Err(error(format!(
                "Could not rearm SC3 USB input 0x81: {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Drop for ButtonEndpoint {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(CBTN_INTERFACE);
        if self.detached {
            let _ = self.handle.attach_kernel_driver(CBTN_INTERFACE);
        }
    }
}

pub struct DirectButtons {
    rx: mpsc::Receiver<Result<char>>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl DirectButtons {
    pub fn collect(&self, mut event: impl FnMut(char)) -> Result<()> {
        for _ in 0..64 {
            match self.rx.try_recv() {
                Ok(result) => {
                    let button = result?;
                    crate::trace::record(
                        "DirectButtons.collect",
                        || serde_json::json!({"button": button}),
                    );
                    event(button);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err(error("The SC3 USB button reader stopped"))
                }
            }
        }
        Ok(())
    }
}

impl Drop for DirectButtons {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(target_os = "linux")]
pub struct Buttons(File);

#[cfg(target_os = "linux")]
impl Buttons {
    pub fn open(device: &Device) -> Result<Self> {
        let (path, _) = find_hidraw(device)
            .filter(|(_, layout)| cbtn_layout(*layout))
            .ok_or_else(|| error("The CBTN v4 interrupt interface was not found"))?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)?;
        Ok(Self(file))
    }

    pub fn drain(&mut self) -> Result<()> {
        for _ in 0..64 {
            let mut pfd = libc::pollfd {
                fd: self.0.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // pfd is one initialized pollfd and the descriptor stays open.
            let status = unsafe { libc::poll(&mut pfd, 1, 50) };
            if status == 0 {
                return Ok(());
            }
            if status < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            let _ = self.next_report()?;
        }
        Err(error("The button event queue did not become idle"))
    }

    fn next_report(&mut self) -> Result<Option<Option<char>>> {
        let mut bytes = [0; 64];
        loop {
            return match self.0.read(&mut bytes) {
                Ok(0) => Err(error("The SC3 button interface was disconnected")),
                Ok(n) => Ok(Some(decode_button(&bytes[..n]))),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(None),
                Err(err) => Err(err.into()),
            };
        }
    }

    pub fn collect(&mut self, mut event: impl FnMut(char)) -> Result<()> {
        for _ in 0..64 {
            match self.next_report()? {
                Some(Some(button)) => event(button),
                Some(None) => (),
                None => break,
            }
        }
        Ok(())
    }
}

pub fn decode_button(report: &[u8]) -> Option<char> {
    match report {
        [19] => Some('A'),
        [12] => Some('B'),
        [18] => Some('C'),
        [13] => Some('D'),
        _ => None,
    }
}

pub fn friendly(err: &Error) -> String {
    match err {
        #[cfg(target_os = "linux")]
        Error::Usb(UsbError::Access) => {
            "USB access is missing. Install the project udev rule and reconnect the SC3.".into()
        }
        #[cfg(target_os = "linux")]
        Error::Io(err) if err.kind() == ErrorKind::PermissionDenied => {
            "Device access is missing. Check the project udev rule and reconnect the SC3.".into()
        }
        #[cfg(windows)]
        Error::Usb(UsbError::Access) => {
            "USB access is denied. Close other SC3 software and reconnect the mixer.".into()
        }
        Error::Usb(UsbError::Busy) => {
            "The SC3 control interface is busy. Close other mixer software and reconnect.".into()
        }
        _ => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_status_is_one_validated_snapshot_and_never_changes_shortcut_mode() {
        struct Snapshot {
            reads: usize,
            writes: usize,
            reply: Vec<u8>,
        }
        impl Reports for Snapshot {
            fn output(&mut self, report: &[u8; 256], _: Duration) -> Result<()> {
                assert_eq!(*report, padded(b"\xa5\x5a\xfc\x01\x02\x16"));
                self.writes += 1;
                Ok(())
            }
            fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
                self.reads += 1;
                Ok(self.reply.clone())
            }
            fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
                panic!("unexpected feature")
            }
            fn get_feature(&mut self) -> Result<Vec<u8>> {
                panic!("unexpected feature")
            }
        }
        let mut reply = padded(b"SC3R\x11\x15\x01\x00");
        reply[0x10..0x19].copy_from_slice(b"CBTN\x04\x13\xfe\xff\x01");
        let mut link = Snapshot {
            reads: 0,
            writes: 0,
            reply: reply.to_vec(),
        };
        for counter in [65534, 65535, 0, 1] {
            link.reply[0x16..0x18].copy_from_slice(&u16::to_le_bytes(counter));
            assert_eq!(
                button_status(&mut link).unwrap(),
                ButtonStatus {
                    counter,
                    button: Some('A'),
                    enabled: true
                }
            );
        }
        assert_eq!((link.reads, link.writes), (4, 4));
        link.reply[0x18] = 0;
        assert!(!button_status(&mut link).unwrap().enabled);
        for len in 0..0x19 {
            assert!(ButtonStatus::parse(&reply[..len]).is_none());
        }
        for offset in [0, 4, 5, 0x10, 0x14, 0x18] {
            let mut bad = reply;
            bad[offset] = 0xff;
            assert!(ButtonStatus::parse(&bad).is_none());
        }
        link.reply = vec![0; 256];
        assert!(button_status(&mut link).is_err());
        assert_eq!(
            (link.reads, link.writes),
            (6, 6),
            "no diagnostic polling/retry loop"
        );
    }

    #[test]
    fn startup_drain_stops_at_idle_and_bounds_a_continuous_stale_queue() {
        use std::collections::VecDeque;
        for idle in [None, Some(None)] {
            let mut queue =
                VecDeque::from([Some(Some('A')), Some(Some('A')), idle, Some(Some('D'))]);
            drain_button_events(|_| Ok(queue.pop_front().unwrap())).unwrap();
            assert_eq!(queue.pop_front(), Some(Some(Some('D'))));
        }
        let mut reads = 0;
        assert!(drain_button_events(|_| {
            reads += 1;
            Ok(Some(Some('A')))
        })
        .is_err());
        assert_eq!(reads, 64);
        assert!(drain_button_events(|_| Err(UsbError::NoDevice.into())).is_err());
    }
    #[cfg(target_os = "linux")]
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
        fs::File,
        os::{fd::OwnedFd, unix::net::UnixDatagram},
    };

    #[test]
    #[cfg(target_os = "linux")]
    fn several_releases_of_the_same_button_are_forwarded_as_separate_events() {
        let (device, receiver) = UnixDatagram::pair().unwrap();
        receiver.set_nonblocking(true).unwrap();
        let mut buttons = Buttons(File::from(OwnedFd::from(receiver)));
        let mut events = Vec::new();
        for payload in [&[19][..], &[19], &[0], &[13]] {
            device.send(payload).unwrap();
        }
        buttons.collect(|button| events.push(button)).unwrap();
        device.send(&[19]).unwrap();
        buttons.collect(|button| events.push(button)).unwrap();
        assert_eq!(events, ['A', 'A', 'D', 'A']);
    }

    #[cfg(target_os = "linux")]
    struct Data0Sender {
        queue: RefCell<VecDeque<u8>>,
        expects_data1: Cell<bool>,
        resets: Cell<u32>,
    }

    #[cfg(target_os = "linux")]
    impl InterruptInput for Data0Sender {
        fn read_packet(&self, data: &mut [u8], _: Duration) -> Result<Option<usize>> {
            let Some(byte) = self.queue.borrow_mut().pop_front() else {
                return Ok(None);
            };
            if self.expects_data1.get() {
                // A real USB host ACKs this stale toggle without delivering the packet.
                return Ok(None);
            }
            data[0] = byte;
            self.expects_data1.set(true);
            Ok(Some(1))
        }

        fn reset_toggle(&self) -> Result<()> {
            self.resets.set(self.resets.get() + 1);
            self.expects_data1.set(false);
            Ok(())
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn repeated_data0_reports_survive_endpoint_rearming() {
        let sender = Data0Sender {
            queue: RefCell::new(VecDeque::from([19, 19, 13, 19])),
            expects_data1: Cell::new(true),
            resets: Cell::new(0),
        };
        // Start with the toggle left behind by an older reader.
        sender.reset_toggle().unwrap();
        let mut data = [0; 64];
        let mut accepted = Vec::new();
        while let Some(len) = rearmed_read(&sender, &mut data, Duration::ZERO).unwrap() {
            accepted.push(decode_button(&data[..len]).unwrap());
        }
        assert_eq!(accepted, ['A', 'A', 'D', 'A']);
        assert_eq!(
            sender.resets.get(),
            5,
            "rearm once before reading and after each transfer, not on idle timeout"
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn startup_drain_does_not_wait_for_a_timeout_on_neutral_reports() {
        let mut queue = VecDeque::from([19, 13]);
        queue.extend(std::iter::repeat_n(0, 100));
        let sender = Data0Sender {
            queue: RefCell::new(queue),
            expects_data1: Cell::new(false),
            resets: Cell::new(0),
        };
        drain_releases(&sender).unwrap();
        assert_eq!(sender.resets.get(), 3);
        assert_eq!(sender.queue.borrow().len(), 99);
    }

    #[test]
    fn probe_attests_lin2_and_smooth_lin2_replies() {
        struct Link {
            marker: [u8; 4],
            reply: Vec<u8>,
        }
        impl Reports for Link {
            fn output(&mut self, report: &[u8; 256], _: Duration) -> Result<()> {
                self.reply = match &report[..6] {
                    b"\xa5\x5a\x00\x00\x16\x00" => VERSION_REPLY.to_vec(),
                    b"\xa5\x5a\xfc\x01\x02\x16" => {
                        let mut reply = padded(b"SC3R\x11\x15\x01\x00");
                        reply[0x10..0x15].copy_from_slice(b"CBTN\x04");
                        reply[0x1c..0x20].copy_from_slice(b"RZ12");
                        reply[0x20..0x24].copy_from_slice(&self.marker);
                        reply[0x24] = 1;
                        reply.to_vec()
                    }
                    other => panic!("unexpected probe command: {other:?}"),
                };
                Ok(())
            }
            fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
                Ok(self.reply.clone())
            }
            fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
                panic!("unexpected feature report")
            }
            fn get_feature(&mut self) -> Result<Vec<u8>> {
                panic!("unexpected feature report")
            }
        }
        for (marker, smooth) in [(*b"LIN2", false), (*b"S104", true)] {
            let mut link = Link {
                marker,
                reply: vec![],
            };
            let profile = probe(&mut link, true).unwrap();
            assert_eq!(profile.firmware, Firmware::RgbZones);
            assert_eq!(profile.cbtn, 4);
            assert!(profile.buttons && profile.interrupt_toggle_fixed);
            assert_eq!(profile.line_in_route, Some(LineInRoute::Headphones));
            assert_eq!(profile.smooth_brightness, smooth);
        }
    }

    #[test]
    fn successful_usb_writes_do_not_count_as_confirmed_shortcut_mode() {
        struct Reply {
            mode: u8,
            queries: u8,
        }
        impl Reports for Reply {
            fn output(&mut self, report: &[u8; 256], _: Duration) -> Result<()> {
                assert_eq!(&report[..6], b"\xa5\x5a\xfc\x01\x02\x16");
                self.queries += 1;
                Ok(())
            }
            fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
                let mut packet = padded(b"SC3R\x11\x15\x01\x00");
                packet[16..21].copy_from_slice(b"CBTN\x04");
                packet[24] = self.mode;
                Ok(packet.to_vec())
            }
            fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
                panic!("unexpected feature report")
            }
            fn get_feature(&mut self) -> Result<Vec<u8>> {
                panic!("unexpected feature report")
            }
        }
        let mut off = Reply {
            mode: 0,
            queries: 0,
        };
        assert!(verify_shortcut_mode(&mut off).is_err());
        assert_eq!(off.queries, 3);
        let mut on = Reply {
            mode: 1,
            queries: 0,
        };
        verify_shortcut_mode(&mut on).unwrap();
        assert_eq!(on.queries, 1);
    }

    #[test]
    fn line_in_requires_readback_of_the_requested_mode() {
        struct Link {
            apply: bool,
            sets: u8,
            queries: u8,
        }
        impl Reports for Link {
            fn output(&mut self, report: &[u8; 256], _: Duration) -> Result<()> {
                match &report[..7] {
                    b"\xa5\x5a\xfc\x02\x06\x02\x16" => self.sets += 1,
                    b"\xa5\x5a\xfc\x01\x02\x16\0" => self.queries += 1,
                    other => panic!("unexpected Line In request: {other:?}"),
                }
                Ok(())
            }
            fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
                assert_eq!(self.sets, 1);
                let mut reply = padded(b"SC3R\x11\x15\x01\x00");
                reply[0x10..0x15].copy_from_slice(b"CBTN\x04");
                reply[0x1c..0x24].copy_from_slice(b"RZ12LIN1");
                // The first GET_REPORT can still contain the previous route.
                if self.apply && self.queries > 1 {
                    reply[0x24] = 2;
                }
                Ok(reply.to_vec())
            }
            fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
                panic!("unexpected feature report")
            }
            fn get_feature(&mut self) -> Result<Vec<u8>> {
                panic!("unexpected feature report")
            }
        }
        for apply in [true, false] {
            let mut link = Link {
                apply,
                sets: 0,
                queries: 0,
            };
            assert_eq!(
                set_line_in_route(&mut link, LineInRoute::UsbMic).is_ok(),
                apply
            );
            assert_eq!(link.queries, if apply { 2 } else { 3 });
        }
    }
}
