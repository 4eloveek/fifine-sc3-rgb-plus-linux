//! Native Windows HID transport, adapted to Rust from wopln/FIFINE-SC3-RGB-Plus
//! v2.5.2: Services/HidDeviceClient.cs and Updater/SC3FirmwareTool.Core/HidTransport.cs.
//! https://github.com/wopln/FIFINE-SC3-RGB-Plus/tree/v2.5.2 (MIT).
//! Windows buffers include report ID 0; the shared SC3 protocol excludes it.

use super::*;
use crate::windows::{raw, wide};
use std::{
    ffi::c_void,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::Win32::{
    Devices::{
        DeviceAndDriverInstallation::*,
        HumanInterfaceDevice::*,
        Properties::{
            DEVPKEY_Device_LastArrivalDate, DEVPKEY_Device_LocationPaths, DEVPROP_TYPE_FILETIME,
            DEVPROP_TYPE_STRING_LIST,
        },
    },
    Foundation::*,
    Storage::FileSystem::{
        CreateFileW, ReadFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    },
    System::{
        Threading::{CreateEventW, ResetEvent, WaitForSingleObject, INFINITE},
        IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED},
    },
};

// CTL_CODE(FILE_DEVICE_KEYBOARD, function, method, FILE_ANY_ACCESS), hidclass.h.
const SET_OUTPUT: u32 = (11 << 16) | (101 << 2) | 1;
const GET_INPUT: u32 = (11 << 16) | (104 << 2) | 2;
const SET_FEATURE: u32 = (11 << 16) | (100 << 2) | 1;
const GET_FEATURE: u32 = (11 << 16) | (100 << 2) | 2;

fn usb_error(code: u32) -> Error {
    Error::Usb(match code {
        ERROR_ACCESS_DENIED => UsbError::Access,
        ERROR_SHARING_VIOLATION | ERROR_BUSY => UsbError::Busy,
        ERROR_DEVICE_NOT_CONNECTED
        | ERROR_NO_SUCH_DEVICE
        | ERROR_FILE_NOT_FOUND
        | ERROR_INVALID_HANDLE => UsbError::NoDevice,
        ERROR_SEM_TIMEOUT | ERROR_TIMEOUT => UsbError::Timeout,
        ERROR_OPERATION_ABORTED => UsbError::Interrupted,
        ERROR_GEN_FAILURE | ERROR_IO_DEVICE => UsbError::Io,
        other => UsbError::Other(format!(
            "Windows {other}: {}",
            std::io::Error::from_raw_os_error(other as i32)
        )),
    })
}

fn open(path: &std::path::Path, access: u32) -> Result<OwnedHandle> {
    let path = wide(path)?;
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(usb_error(unsafe { GetLastError() }));
    }
    // Ownership is transferred exactly once and closes the handle on drop.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

#[derive(Clone)]
struct Identity {
    device: Device,
    caps: HIDP_CAPS,
    vid: u16,
    pid: u16,
}

impl Identity {
    fn normal(&self) -> bool {
        let d = &self.device;
        (self.vid, self.pid) == NORMAL
            && d.revision == "0100"
            && d.manufacturer == "MV-SILICON"
            && d.product == "fifine SC3"
            && d.serial == "20190808"
            && d.native_path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("&mi_04")
            && self.caps.UsagePage == 0xff00
            && self.caps.Usage == 0x55aa
            && matches!(self.caps.InputReportByteLength, 257 | 64)
            && self.caps.OutputReportByteLength == 257
            && self.caps.FeatureReportByteLength == 9
    }

    fn boot(&self) -> bool {
        (self.vid, self.pid) == BOOT
            && self.caps.InputReportByteLength == 257
            && self.caps.OutputReportByteLength == 257
    }

    fn buttons(&self) -> bool {
        (self.vid, self.pid) == NORMAL
            && self.device.revision == "0100"
            && self.device.manufacturer == "MV-SILICON"
            && self.device.product == "fifine SC3"
            && self.device.serial == "20190808"
            && self
                .device
                .native_path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("&mi_03")
            && self.caps.UsagePage == 0xff
            && self.caps.Usage == 1
            && self.caps.InputReportByteLength == 2
            && self.caps.OutputReportByteLength == 0
            && self.caps.FeatureReportByteLength == 0
    }
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(&units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())])
}

fn physical_port(mut node: u32) -> Option<(String, u64)> {
    // Walk from the HID collection through MI_04/MI_03 to the physical USB
    // device. Its location path survives the normal -> FlashBoot VID/PID change.
    for _ in 0..12 {
        let mut id = [0; 512];
        if unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), id.len() as u32, 0) } != CR_SUCCESS {
            return None;
        }
        let id = text(&id).to_ascii_uppercase();
        if id.starts_with("USB\\VID_") && !id.split('\\').nth(1)?.contains("&MI_") {
            let mut value = [0u16; 2048];
            let mut bytes = (value.len() * 2) as u32;
            let mut kind = 0;
            let status = unsafe {
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_LocationPaths,
                    &mut kind,
                    value.as_mut_ptr().cast(),
                    &mut bytes,
                    0,
                )
            };
            if status != CR_SUCCESS || kind != DEVPROP_TYPE_STRING_LIST {
                return None;
            }
            let port = text(&value).to_ascii_uppercase();
            if port.is_empty() || !port.contains("USB(") {
                return None;
            }
            let mut arrival = 0u64;
            let mut bytes = 8;
            let status = unsafe {
                CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_LastArrivalDate,
                    &mut kind,
                    (&mut arrival as *mut u64).cast(),
                    &mut bytes,
                    0,
                )
            };
            if status != CR_SUCCESS || kind != DEVPROP_TYPE_FILETIME || bytes != 8 {
                arrival = 0;
            }
            return Some((port, arrival));
        }
        let mut parent = 0;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            return None;
        }
        node = parent;
    }
    None
}

fn inspect(path: PathBuf, port: String, generation: u64) -> Option<Identity> {
    let handle = open(&path, 0).ok()?;
    let mut attributes = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    let mut prep = 0;
    if !unsafe { HidD_GetAttributes(raw(&handle), &mut attributes) } {
        return None;
    }
    let ids = (attributes.VendorID, attributes.ProductID);
    if !matches!(ids, NORMAL | BOOT) || !unsafe { HidD_GetPreparsedData(raw(&handle), &mut prep) } {
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    let status = unsafe { HidP_GetCaps(prep, &mut caps) };
    unsafe { HidD_FreePreparsedData(prep) };
    if status < 0 {
        return None;
    }
    let string = |getter: unsafe extern "system" fn(HANDLE, *mut c_void, u32) -> bool| {
        let mut data = [0u16; 256];
        if unsafe {
            getter(
                raw(&handle),
                data.as_mut_ptr().cast(),
                (data.len() * 2) as u32,
            )
        } {
            text(&data)
        } else {
            String::new()
        }
    };
    Some(Identity {
        device: Device {
            kind: if ids == NORMAL {
                Kind::Normal
            } else {
                Kind::Boot
            },
            port,
            bus: 0,
            address: 0,
            manufacturer: string(HidD_GetManufacturerString),
            product: string(HidD_GetProductString),
            serial: string(HidD_GetSerialNumberString),
            revision: format!("{:04x}", attributes.VersionNumber),
            native_path: path,
            generation,
        },
        caps,
        vid: ids.0,
        pid: ids.1,
    })
}

fn enumerate() -> Vec<Identity> {
    let mut guid = windows_sys::core::GUID::default();
    unsafe { HidD_GetHidGuid(&mut guid) };
    let set = unsafe {
        SetupDiGetClassDevsW(
            &guid,
            ptr::null(),
            ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == -1 {
        return Vec::new();
    }
    let mut found = Vec::new();
    for index in 0..4096 {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(set, ptr::null(), &guid, index, &mut interface) }
            == 0
        {
            if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                break;
            }
            continue;
        }
        let mut needed = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                ptr::null_mut(),
                0,
                &mut needed,
                ptr::null_mut(),
            )
        };
        if !(8..=65536).contains(&needed) {
            continue;
        }
        // u32 allocation satisfies the native detail structure's alignment.
        let mut storage = vec![0u32; (needed as usize).div_ceil(4)];
        let detail = storage
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        let mut info = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        unsafe { (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 };
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                detail,
                needed,
                &mut needed,
                &mut info,
            )
        } == 0
        {
            continue;
        }
        let units = unsafe {
            std::slice::from_raw_parts(
                storage.as_ptr().cast::<u8>().add(4).cast::<u16>(),
                (needed as usize - 4) / 2,
            )
        };
        let path = text(units);
        let lower = path.to_ascii_lowercase();
        if !(lower.contains("vid_3142&pid_0c33") || lower.contains("vid_0000&pid_2244")) {
            continue;
        }
        if let Some(identity) = physical_port(info.DevInst)
            .and_then(|(port, generation)| inspect(path.into(), port, generation))
        {
            found.push(identity);
        }
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    found
}

pub fn discover() -> Vec<Device> {
    let mut devices: Vec<_> = enumerate()
        .into_iter()
        .filter(|x| x.normal() || x.boot())
        .map(|x| x.device)
        .collect();
    devices.sort_by(|a, b| a.port.cmp(&b.port));
    devices
}

pub fn has_cbtn_descriptor(device: &Device) -> bool {
    enumerate().iter().any(|x| {
        x.buttons() && x.device.port == device.port && x.device.generation == device.generation
    })
}

/// Control commands have a deadline. Unlike idle interrupt reads, a timed-out
/// command is cancelled/reaped and never reported as successful.
fn transfer(
    handle: &OwnedHandle,
    code: u32,
    input: &[u8],
    output: &mut [u8],
    timeout: Duration,
) -> Result<usize> {
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(usb_error(unsafe { GetLastError() }));
    }
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    let mut operation = OVERLAPPED {
        hEvent: raw(&event),
        ..Default::default()
    };
    let issued = unsafe {
        DeviceIoControl(
            raw(handle),
            code,
            if input.is_empty() {
                ptr::null()
            } else {
                input.as_ptr().cast()
            },
            input.len() as u32,
            if output.is_empty() {
                ptr::null_mut()
            } else {
                output.as_mut_ptr().cast()
            },
            output.len() as u32,
            ptr::null_mut(),
            &mut operation,
        )
    };
    if issued == 0 {
        let code = unsafe { GetLastError() };
        if code != ERROR_IO_PENDING {
            return Err(usb_error(code));
        }
    }
    let wait = if issued != 0 {
        WAIT_OBJECT_0
    } else {
        unsafe {
            WaitForSingleObject(
                raw(&event),
                timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32,
            )
        }
    };
    if wait != WAIT_OBJECT_0 {
        unsafe {
            CancelIoEx(raw(handle), &operation);
            // Windows may still own all pointers until cancellation completes.
            WaitForSingleObject(raw(&event), INFINITE);
        }
    }
    let mut count = 0;
    let result = unsafe { GetOverlappedResult(raw(handle), &operation, &mut count, 0) };
    if wait == WAIT_TIMEOUT {
        return Err(UsbError::Timeout.into());
    }
    if result == 0 {
        return Err(usb_error(unsafe { GetLastError() }));
    }
    if wait != WAIT_OBJECT_0 {
        return Err(UsbError::Io.into());
    }
    Ok(count as usize)
}

pub struct Connection {
    handle: OwnedHandle,
    identity: Identity,
}

fn control_payload(report: &[u8], transferred: usize) -> Result<Vec<u8>> {
    // GET_INPUT / GET_FEATURE keep the synthetic ID at byte 0, but Windows
    // normally counts only device payload bytes. See hidapi's hid_get_report:
    // https://github.com/libusb/hidapi/blob/hidapi-0.14.0/windows/hid.c
    // The HIDClass IOCTL contract also permits an unspecified count (0):
    // https://learn.microsoft.com/windows-hardware/drivers/ddi/hidclass/ni-hidclass-ioctl_hid_get_input_report
    // In that case, use the initialized report buffer, as upstream RGB+ does;
    // the SC3 protocol still verifies the reply signature and acknowledgements.
    // ReadFile interrupt completions use different framing/count semantics.
    if report.len() < 2 || transferred > report.len() || report.first() != Some(&0) {
        return Err(error(format!(
            "Invalid Windows HID control report: transferred={transferred}, buffer={}, report ID={:02x?}",
            report.len(), report.first()
        )));
    }
    let payload_len = if transferred == 0 || transferred == report.len() {
        report.len() - 1
    } else {
        transferred
    };
    // Preserve a reported short payload; zero padding must not turn it into a
    // complete firmware ACK, and the last real byte must not be dropped.
    Ok(report[1..=payload_len].to_vec())
}

impl Connection {
    pub fn open(expected: &Device) -> Result<Self> {
        let identity = enumerate()
            .into_iter()
            .find(|x| x.device.same_connection(expected) && (x.normal() || x.boot()))
            .ok_or_else(|| error("The selected SC3 HID device is no longer present"))?;
        let handle = open(&identity.device.native_path, GENERIC_READ | GENERIC_WRITE)?;
        Ok(Self { handle, identity })
    }

    fn write(&self, code: u32, payload: &[u8], timeout: Duration) -> Result<()> {
        let mut report = vec![0; payload.len() + 1];
        report[1..].copy_from_slice(payload);
        let started = std::time::Instant::now();
        let result = transfer(&self.handle, code, &report, &mut [], timeout);
        if self.identity.device.kind == Kind::Boot || result.is_err() {
            crate::trace::record("HID.output", || {
                serde_json::json!({
                    "ioctl": code, "kind": self.identity.device.kind,
                    "prefix": &payload[..payload.len().min(16)], "elapsed_ms": started.elapsed().as_millis(),
                    "timeout_ms": timeout.as_millis(), "error": result.as_ref().err().map(ToString::to_string),
                })
            });
        }
        result?;
        Ok(())
    }

    fn read(&self, code: u32, length: usize, timeout: Duration) -> Result<Vec<u8>> {
        let mut report = vec![0; length];
        let started = std::time::Instant::now();
        let result = transfer(&self.handle, code, &[], &mut report, timeout);
        if self.identity.device.kind == Kind::Boot || result.is_err() {
            crate::trace::record("HID.input", || {
                serde_json::json!({
                    "ioctl": code, "kind": self.identity.device.kind,
                    "prefix": &report[..report.len().min(17)], "elapsed_ms": started.elapsed().as_millis(),
                    "timeout_ms": timeout.as_millis(), "transferred": result.as_ref().ok(),
                    "error": result.as_ref().err().map(ToString::to_string),
                })
            });
        }
        let transferred = result?;
        control_payload(&report, transferred)
            .map_err(|err| error(format!("HID IOCTL 0x{code:08x}: {err}")))
    }
}

impl Reports for Connection {
    fn output(&mut self, payload: &[u8; 256], timeout: Duration) -> Result<()> {
        self.write(SET_OUTPUT, payload, timeout)
    }
    fn input(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        self.read(
            GET_INPUT,
            self.identity.caps.InputReportByteLength as usize,
            timeout,
        )
    }
    fn set_feature(&mut self, payload: &[u8; 8]) -> Result<()> {
        if self.identity.device.kind != Kind::Normal {
            return Err(error("FlashBoot entry is only valid in normal mode"));
        }
        self.write(SET_FEATURE, payload, Duration::from_secs(2))
    }
    fn get_feature(&mut self) -> Result<Vec<u8>> {
        if self.identity.device.kind != Kind::Normal {
            return Err(error("FlashBoot entry is only valid in normal mode"));
        }
        self.read(GET_FEATURE, 9, Duration::from_secs(2))
    }
}

struct InterruptState {
    operation: OVERLAPPED,
    report: [u8; 2],
}

/// One persistent ReadFile, as in upstream ReadInterruptReportAsync. An idle
/// wait is only an opportunity to check shutdown; it must not cancel the read
/// and discard a release racing that cancellation. No recurring FC/02 polling:
/// upstream v2.5.1 removed it because it could freeze the mixer and audio.
struct InterruptRead<'a> {
    handle: &'a OwnedHandle,
    event: OwnedHandle,
    // Windows owns these addresses while pending, including between read calls.
    // Box keeps them stable when the reader moves; Drop reaps before freeing it.
    state: Box<InterruptState>,
    pending: bool,
    request: u64,
    last_idle: std::time::Instant,
}

impl<'a> InterruptRead<'a> {
    fn new(handle: &'a OwnedHandle) -> Result<Self> {
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            return Err(usb_error(unsafe { GetLastError() }));
        }
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        Ok(Self {
            handle,
            event,
            state: Box::new(InterruptState {
                operation: OVERLAPPED::default(),
                report: [0; 2],
            }),
            pending: false,
            request: 0,
            last_idle: std::time::Instant::now(),
        })
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Option<char>>> {
        if !self.pending {
            if unsafe { ResetEvent(raw(&self.event)) } == 0 {
                return Err(usb_error(unsafe { GetLastError() }));
            }
            self.state.operation = OVERLAPPED {
                hEvent: raw(&self.event),
                ..Default::default()
            };
            self.state.report = [0; 2];
            self.request += 1;
            let issued = unsafe {
                ReadFile(
                    raw(self.handle),
                    self.state.report.as_mut_ptr(),
                    2,
                    ptr::null_mut(),
                    &mut self.state.operation,
                )
            };
            if issued == 0 {
                let code = unsafe { GetLastError() };
                crate::trace::record(
                    "ReadFile.issue",
                    || serde_json::json!({"request": self.request, "handle": raw(self.handle) as usize, "code": code}),
                );
                if code != ERROR_IO_PENDING {
                    return Err(usb_error(code));
                }
            } else {
                crate::trace::record(
                    "ReadFile.issue",
                    || serde_json::json!({"request": self.request, "handle": raw(self.handle) as usize, "code": 0}),
                );
            }
            self.pending = true;
        }
        let wait = unsafe {
            WaitForSingleObject(
                raw(&self.event),
                timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32,
            )
        };
        if wait == WAIT_TIMEOUT {
            if self.last_idle.elapsed() >= Duration::from_secs(5) {
                crate::trace::record(
                    "ReadFile.pending",
                    || serde_json::json!({"request": self.request, "handle": raw(self.handle) as usize}),
                );
                self.last_idle = std::time::Instant::now();
            }
            return Ok(None);
        }
        if wait != WAIT_OBJECT_0 {
            let err = usb_error(unsafe { GetLastError() });
            self.cancel();
            return Err(err);
        }
        let mut count = 0;
        let ok =
            unsafe { GetOverlappedResult(raw(self.handle), &self.state.operation, &mut count, 0) };
        if ok == 0 {
            let err = usb_error(unsafe { GetLastError() });
            crate::trace::record(
                "ReadFile.failed",
                || serde_json::json!({"request": self.request, "error": err.to_string()}),
            );
            self.cancel();
            return Err(err);
        }
        self.pending = false;
        crate::trace::record(
            "ReadFile.complete",
            || serde_json::json!({"request": self.request, "transferred": count, "report": self.state.report}),
        );
        if count != 2 || self.state.report[0] != 0 {
            return Err(error(format!(
                "Invalid CBTN v4 Windows HID report: transferred={count}, report={:02x?}",
                self.state.report
            )));
        }
        let button = decode_button(&self.state.report[1..]);
        crate::trace::record(
            "decode_button",
            || serde_json::json!({"request": self.request, "button": button}),
        );
        Ok(Some(button))
    }

    fn cancel(&mut self) {
        if self.pending {
            crate::trace::record(
                "ReadFile.cancel",
                || serde_json::json!({"request": self.request}),
            );
            unsafe {
                CancelIoEx(raw(self.handle), &self.state.operation);
                // Cancellation can race a successful completion. Either way the
                // kernel must release both buffers before they can be dropped.
                let mut count = 0;
                GetOverlappedResult(raw(self.handle), &self.state.operation, &mut count, 1);
            }
            self.pending = false;
        }
    }
}

impl Drop for InterruptRead<'_> {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub struct ButtonEndpoint(OwnedHandle);

impl ButtonEndpoint {
    fn open_event(device: &Device) -> Result<Self> {
        let events: Vec<_> = enumerate()
            .into_iter()
            .filter(|x| {
                x.buttons()
                    && x.device.port == device.port
                    && x.device.generation == device.generation
            })
            .collect();
        let [event] = events.as_slice() else {
            return Err(error("The CBTN v4 interrupt interface was not found"));
        };
        crate::trace::record(
            "ButtonEndpoint.open",
            || serde_json::json!({"path": event.device.native_path, "port": event.device.port, "generation": event.device.generation}),
        );
        Ok(Self(open(&event.device.native_path, GENERIC_READ)?))
    }

    pub fn open(device: &Device, profile: &Profile) -> Result<Self> {
        if device.kind != Kind::Normal || !profile.current() {
            return Err(error(
                "Windows HID buttons require verified CBTN v4 firmware",
            ));
        }
        Self::open_event(device)
    }

    pub fn drain(&self) -> Result<()> {
        crate::trace::record("ButtonEndpoint.drain", || serde_json::json!({}));
        let mut reader = InterruptRead::new(&self.0)?;
        drain_button_events(|timeout| reader.read(timeout))
    }

    pub fn listen(self) -> Result<DirectButtons> {
        crate::trace::record("ButtonEndpoint.listen", || serde_json::json!({}));
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("sc3-cbtn-hid".into())
            .spawn(move || {
                let mut reader = match InterruptRead::new(&self.0) {
                    Ok(reader) => reader,
                    Err(err) => {
                        let _ = tx.send(Err(err));
                        return;
                    }
                };
                while !stopped.load(Ordering::Relaxed) {
                    match reader.read(Duration::from_millis(100)) {
                        Ok(Some(Some(button))) => {
                            crate::trace::record(
                                "DirectButtons.enqueue",
                                || serde_json::json!({"button": button}),
                            );
                            if tx.send(Ok(button)).is_err() {
                                break;
                            }
                        }
                        Ok(Some(None)) => thread::sleep(Duration::from_millis(25)),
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

pub struct Buttons(DirectButtons);
impl Buttons {
    pub fn open(device: &Device) -> Result<Self> {
        Ok(Self(ButtonEndpoint::open_event(device)?.listen()?))
    }
    pub fn collect(&mut self, event: impl FnMut(char)) -> Result<()> {
        self.0.collect(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        Storage::FileSystem::{WriteFile, PIPE_ACCESS_INBOUND},
        System::Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, PIPE_WAIT,
        },
    };

    struct ControlReplies {
        report_len: usize,
        transferred: usize,
        empty: bool,
        reply: [u8; 256],
        queries: usize,
        fixed_toggle: bool,
    }

    impl Reports for ControlReplies {
        fn output(&mut self, payload: &[u8; 256], _: Duration) -> Result<()> {
            self.queries += 1;
            self.reply = match &payload[..6] {
                b"\xa5\x5a\x00\x00\x16\x00" => padded(VERSION_REPLY),
                b"\xa5\x5a\xfc\x01\x02\x16" => {
                    let mut reply = padded(b"SC3R\x11\x15\x01\x00");
                    reply[0x10..0x15].copy_from_slice(b"CBTN\x04");
                    reply[0x1c..0x25].copy_from_slice(b"RZ12LIN1\x02");
                    if self.fixed_toggle {
                        reply[0x23] = b'2';
                    }
                    reply
                }
                other => panic!("Unexpected diagnostic command: {other:?}"),
            };
            Ok(())
        }

        fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
            let mut report = vec![0; self.report_len];
            if !self.empty {
                report[1..].copy_from_slice(&self.reply[..self.report_len - 1]);
            }
            control_payload(&report, self.transferred)
        }

        fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
            panic!("Diagnostics must not enter FlashBoot")
        }

        fn get_feature(&mut self) -> Result<Vec<u8>> {
            panic!("Diagnostics must not enter FlashBoot")
        }
    }

    #[test]
    fn windows_control_reads_probe_rgb_zones_with_native_completion_counts() {
        // Native HID control completions exclude the synthetic report ID. Some
        // stacks return the full buffer length or leave the count unspecified (0).
        for (report_len, transferred) in [
            (257, 256),
            (257, 257),
            (257, 0),
            (64, 63),
            (64, 64),
            (64, 0),
            (257, 63),
        ] {
            let mut link = ControlReplies {
                report_len,
                transferred,
                empty: false,
                reply: [0; 256],
                queries: 0,
                fixed_toggle: false,
            };
            let profile = probe(&mut link, true).unwrap_or_else(|err| {
                panic!("buffer={report_len}, transferred={transferred}: {err}")
            });
            assert_eq!(profile.firmware, Firmware::RgbZones);
            assert!(profile.buttons && profile.current());
            assert!(!profile.interrupt_toggle_fixed);
            assert_eq!(profile.line_in_route, Some(LineInRoute::UsbMic));
            assert_eq!(link.queries, 2);
        }
    }

    #[test]
    fn windows_control_reads_preserve_short_payloads_and_feature_ack() {
        let mut report = [0xcc; 257];
        report[0] = 0;
        report[1..1 + VERSION_REPLY.len()].copy_from_slice(VERSION_REPLY);
        assert_eq!(
            control_payload(&report, VERSION_REPLY.len()).unwrap(),
            VERSION_REPLY
        );

        let ack = b"\x00\x55\x01\x00\x03\x04\x00\x08\x00";
        for count in [8, 9, 0] {
            assert_eq!(control_payload(ack, count).unwrap(), &ack[1..]);
        }
        // A short feature reply must remain short, never be padded into an ACK.
        assert_eq!(control_payload(ack, 7).unwrap().len(), 7);
    }

    #[test]
    fn windows_control_reads_reject_bad_framing_and_empty_probe_results() {
        for (report, transferred) in [
            (&[][..], 0),
            (&[0][..], 0),
            (&[0][..], 1),
            (&[0, 0x55][..], 3),
            (&[0, 0x55][..], usize::MAX),
            (&[1, 0x55][..], 1),
            (&[1, 0x55][..], 2),
            (&[1, 0x55][..], 0),
        ] {
            assert!(control_payload(report, transferred).is_err());
        }
        let mut empty = ControlReplies {
            report_len: 257,
            transferred: 0,
            empty: true,
            reply: [0; 256],
            queries: 0,
            fixed_toggle: false,
        };
        let err = probe(&mut empty, true).unwrap_err().to_string();
        assert!(err.contains("DSP version"), "{err}");
        assert_eq!(empty.queries, 3);
    }

    #[test]
    fn windows_probe_distinguishes_the_cbtn_candidate_and_preserves_line_in() {
        let mut link = ControlReplies {
            report_len: 257,
            transferred: 256,
            empty: false,
            reply: [0; 256],
            queries: 0,
            fixed_toggle: true,
        };
        let profile = probe(&mut link, true).unwrap();
        assert!(profile.interrupt_toggle_fixed && profile.buttons && profile.supports_line_in());
        assert_eq!(profile.line_in_route, Some(LineInRoute::UsbMic));
    }

    fn pipe() -> (ButtonEndpoint, OwnedHandle) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let name = wide(format!(
            r"\\.\pipe\sc3-hid-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
        .unwrap();
        let server = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
                1,
                64,
                64,
                0,
                ptr::null(),
            )
        };
        assert_ne!(server, INVALID_HANDLE_VALUE);
        let server = unsafe { OwnedHandle::from_raw_handle(server) };
        let client = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        assert_ne!(client, INVALID_HANDLE_VALUE);
        let client = unsafe { OwnedHandle::from_raw_handle(client) };
        let mut connection = OVERLAPPED::default();
        let connected = unsafe { ConnectNamedPipe(raw(&server), &mut connection) };
        assert!(connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED);
        (ButtonEndpoint(server), client)
    }

    fn write_event(client: &OwnedHandle, report: &[u8]) {
        let mut count = 0;
        assert_ne!(
            unsafe {
                WriteFile(
                    raw(client),
                    report.as_ptr(),
                    report.len() as u32,
                    &mut count,
                    ptr::null_mut(),
                )
            },
            0
        );
        assert_eq!(count as usize, report.len());
    }

    #[test]
    fn windows_interrupt_read_stays_pending_across_idle_waits_and_keeps_late_releases() {
        // Real overlapped I/O, not a mock of ReadFile. A release can complete
        // between two wait calls and must still reach the consumer exactly once.
        let (endpoint, client) = pipe();
        let mut reader = InterruptRead::new(&endpoint.0).unwrap();
        for _ in 0..3 {
            assert!(reader.read(Duration::from_millis(5)).unwrap().is_none());
            let mut count = 0;
            assert_eq!(
                unsafe {
                    GetOverlappedResult(raw(&endpoint.0), &reader.state.operation, &mut count, 0)
                },
                0
            );
            assert_eq!(
                unsafe { GetLastError() },
                ERROR_IO_INCOMPLETE,
                "idle must leave the kernel read pending, not cancelled"
            );
        }
        write_event(&client, &[0, 19]);
        assert_eq!(
            reader.read(Duration::from_secs(1)).unwrap(),
            Some(Some('A'))
        );
        assert!(reader.read(Duration::ZERO).unwrap().is_none());
        write_event(&client, &[0, 19]);
        assert_eq!(
            reader.read(Duration::from_secs(1)).unwrap(),
            Some(Some('A'))
        );
        drop(client);
        assert!(reader.read(Duration::from_secs(1)).is_err());
    }

    #[test]
    fn windows_interrupt_reader_delivers_repeated_and_queued_a_b_c_d_events() {
        let (endpoint, client) = pipe();
        let buttons = endpoint.listen().unwrap();
        for _ in 0..8 {
            for key in [19, 19, 12, 12, 18, 18, 13, 13, 0] {
                write_event(&client, &[0, key]);
            }
        }
        let expected: Vec<_> = "AABBCCDD".chars().cycle().take(64).collect();
        let mut actual = Vec::new();
        for _ in 0..expected.len() {
            actual.push(
                buttons
                    .rx
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap(),
            );
        }
        assert_eq!(actual, expected);
        assert!(buttons.rx.recv_timeout(Duration::from_millis(150)).is_err());
        write_event(&client, &[0, 19]);
        assert_eq!(
            buttons
                .rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap(),
            'A'
        );
        drop(client);
        assert!(buttons
            .rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .is_err());
    }

    #[test]
    fn windows_startup_drain_accepts_neutral_reports_and_discards_old_releases() {
        let (endpoint, client) = pipe();
        write_event(&client, &[0, 19]);
        write_event(&client, &[0, 13]);
        write_event(&client, &[0, 0]);
        write_event(&client, &[0, 12]);
        endpoint.drain().unwrap();
        let mut reader = InterruptRead::new(&endpoint.0).unwrap();
        assert_eq!(
            reader.read(Duration::from_secs(1)).unwrap(),
            Some(Some('B'))
        );
    }

    #[test]
    fn windows_pending_reads_are_cancelled_on_drop_and_the_endpoint_can_be_reused() {
        let (endpoint, client) = pipe();
        for _ in 0..3 {
            let mut reader = InterruptRead::new(&endpoint.0).unwrap();
            assert!(reader.read(Duration::from_millis(5)).unwrap().is_none());
            drop(reader);
            write_event(&client, &[0, 19]);
            let mut restarted = InterruptRead::new(&endpoint.0).unwrap();
            assert_eq!(
                restarted.read(Duration::from_secs(1)).unwrap(),
                Some(Some('A'))
            );
        }
        let buttons = ButtonEndpoint(endpoint.0.try_clone().unwrap())
            .listen()
            .unwrap();
        write_event(&client, &[0, 13]);
        assert_eq!(
            buttons
                .rx
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap(),
            'D'
        );
        drop(buttons);
        write_event(&client, &[0, 12]);
        let mut restarted = InterruptRead::new(&endpoint.0).unwrap();
        assert_eq!(
            restarted.read(Duration::from_secs(1)).unwrap(),
            Some(Some('B'))
        );
    }

    #[test]
    fn windows_interrupt_reader_rejects_truncated_and_numbered_reports() {
        for report in [&[0][..], &[1, 19][..]] {
            let (endpoint, client) = pipe();
            write_event(&client, report);
            let mut reader = InterruptRead::new(&endpoint.0).unwrap();
            assert!(reader
                .read(Duration::from_secs(1))
                .unwrap_err()
                .to_string()
                .contains("Invalid CBTN v4 Windows HID report"));
        }
    }

    #[test]
    fn windows_hid_profiles_reject_wrong_interfaces_and_report_lengths() {
        let mut identity = Identity {
            device: Device {
                kind: Kind::Normal,
                port: "PCIROOT(0)#USBROOT(0)#USB(3)".into(),
                bus: 0,
                address: 0,
                manufacturer: "MV-SILICON".into(),
                product: "fifine SC3".into(),
                serial: "20190808".into(),
                revision: "0100".into(),
                native_path: r"\\?\hid#vid_3142&pid_0c33&mi_04#test".into(),
                generation: 1,
            },
            caps: HIDP_CAPS {
                UsagePage: 0xff00,
                Usage: 0x55aa,
                InputReportByteLength: 257,
                OutputReportByteLength: 257,
                FeatureReportByteLength: 9,
                ..Default::default()
            },
            vid: NORMAL.0,
            pid: NORMAL.1,
        };
        assert!(identity.normal());
        identity.caps.InputReportByteLength = 64;
        assert!(identity.normal());
        identity.caps.InputReportByteLength = 63;
        assert!(!identity.normal());
        identity.device.native_path = r"\\?\hid#vid_3142&pid_0c33&mi_03#test".into();
        identity.caps = HIDP_CAPS {
            UsagePage: 0xff,
            Usage: 1,
            InputReportByteLength: 2,
            ..Default::default()
        };
        assert!(identity.buttons() && !identity.normal());
        identity.caps.UsagePage = 0x0c;
        assert!(!identity.buttons());
    }
}
