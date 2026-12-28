use super::*;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Erasing,
    Metadata,
    Select,
    Prepare,
    Data,
    Ack,
    Finalize,
}

struct Simulator {
    kind: Kind,
    addr: u8,
    stage: usize,
    initial_firmware: Firmware,
    return_firmware: Firmware,
    initial_line_in: bool,
    return_line_in: bool,
    initial_fixed: bool,
    return_fixed: bool,
    initial_smooth: bool,
    return_smooth: bool,
    boot_on_other_port: bool,
    wrong_ack: bool,
    stale_erase: bool,
    feature_set: bool,
    metadata: [u8; 256],
    normal_reply: [u8; 256],
    last: [u8; 256],
    state: State,
    erase_reads: usize,
    erase_polls: Vec<usize>,
    parts: Vec<&'static str>,
    data_reports: Vec<usize>,
    block_in_sector: usize,
    sector_index: usize,
    section_report_count: usize,
    total_reports: usize,
    finalized: usize,
    sleeps: Vec<u64>,
}

impl Simulator {
    fn new(package: &Package) -> Self {
        let (initial_firmware, return_firmware) = match package.target {
            Target::Rgb => (Firmware::Stock, Firmware::Rgb15),
            Target::RgbZones | Target::RgbZonesCbtn | Target::RgbZonesCbtnSmooth => {
                (Firmware::Rgb15, Firmware::RgbZones)
            }
            Target::Stock => (Firmware::Rgb15, Firmware::Stock),
        };
        Self {
            kind: Kind::Normal,
            addr: 2,
            stage: 0,
            initial_firmware,
            return_firmware,
            initial_line_in: false,
            return_line_in: matches!(
                package.target,
                Target::RgbZones | Target::RgbZonesCbtn | Target::RgbZonesCbtnSmooth
            ),
            initial_fixed: false,
            return_fixed: matches!(
                package.target,
                Target::RgbZonesCbtn | Target::RgbZonesCbtnSmooth
            ),
            initial_smooth: false,
            return_smooth: package.target == Target::RgbZonesCbtnSmooth,
            boot_on_other_port: false,
            wrong_ack: false,
            stale_erase: false,
            feature_set: false,
            metadata: package.metadata,
            normal_reply: [0; 256],
            last: [0; 256],
            state: State::Idle,
            erase_reads: 0,
            erase_polls: vec![],
            parts: vec![],
            data_reports: vec![],
            block_in_sector: 0,
            sector_index: 0,
            section_report_count: 0,
            total_reports: 0,
            finalized: 0,
            sleeps: vec![],
        }
    }

    fn device(&self) -> Device {
        Device {
            kind: self.kind,
            port: if self.kind == Kind::Boot && self.boot_on_other_port {
                "usb-other"
            } else {
                "usb-sc3"
            }
            .into(),
            bus: 3,
            address: self.addr,
            manufacturer: "MV-SILICON".into(),
            product: "fifine SC3".into(),
            serial: "20190808".into(),
            revision: "0100".into(),
            native_path: PathBuf::new(),
            generation: 0,
        }
    }

    fn firmware(&self) -> Firmware {
        if self.finalized < 2 {
            self.initial_firmware
        } else {
            self.return_firmware
        }
    }

    fn selection(&self) -> [u8; 256] {
        let mut ret = self.metadata;
        ret[8..13].copy_from_slice(if self.stage == 0 {
            b"\xff\x55\xff\xff\xff"
        } else {
            b"\x55\x55\xff\xff\xff"
        });
        ret
    }

    fn expected_parts(&self) -> &[&'static str] {
        if self.stage == 0 {
            &["constdat"]
        } else {
            &["codedata", "constdat"]
        }
    }
}

struct Mock(Rc<RefCell<Simulator>>);
struct Link(Rc<RefCell<Simulator>>, Kind);

impl Adapter for Mock {
    fn on_port(&mut self, port: &str) -> Result<Option<Device>> {
        let device = self.0.borrow().device();
        Ok((device.port == port).then_some(device))
    }

    fn open(&mut self, device: &Device) -> Result<Box<dyn Reports>> {
        assert_eq!(*device, self.0.borrow().device());
        Ok(Box::new(Link(self.0.clone(), device.kind)))
    }

    fn has_buttons(&mut self, _: &Device) -> bool {
        matches!(
            self.0.borrow().firmware(),
            Firmware::Rgb15 | Firmware::RgbZones
        )
    }

    fn delay(&mut self, duration: Duration) {
        self.0.borrow_mut().sleeps.push(duration.as_millis() as u64);
    }
}

impl Reports for Link {
    fn output(&mut self, payload: &[u8; 256], timeout: Duration) -> Result<()> {
        let mut sim = self.0.borrow_mut();
        if self.1 == Kind::Normal {
            let firmware = sim.firmware();
            let reply = match &payload[..6] {
                b"\xa5\x5a\x00\x00\x16\x00" => {
                    usb::padded(b"\xa5\x5a\x00\x07\x31\x00\x01\x01\x01\x21\x05\x16")
                }
                b"\xa5\x5a\xfc\x01\x02\x16"
                    if matches!(firmware, Firmware::Rgb15 | Firmware::RgbZones) =>
                {
                    let mut report = usb::padded(b"SC3R\x11\x15\x01\x00");
                    report[16..21].copy_from_slice(b"CBTN\x04");
                    if firmware == Firmware::RgbZones {
                        report[0x1c..0x20].copy_from_slice(b"RZ12");
                        if (sim.finalized < 2 && sim.initial_line_in)
                            || (sim.finalized >= 2 && sim.return_line_in)
                        {
                            let fixed = if sim.finalized < 2 {
                                sim.initial_fixed
                            } else {
                                sim.return_fixed
                            };
                            let smooth = if sim.finalized < 2 {
                                sim.initial_smooth
                            } else {
                                sim.return_smooth
                            };
                            report[0x20..0x24].copy_from_slice(if !fixed {
                                b"LIN1"
                            } else if smooth {
                                b"S104"
                            } else {
                                b"LIN2"
                            });
                        }
                    }
                    report
                }
                b"\xa5\x5a\xfc\x01\x02\x16" => sim.normal_reply,
                b"\xa5\x5a\xfc\x00\x16\x00" if firmware == Firmware::Stock => {
                    usb::padded(b"\xa5\x5a\xfc\x05\xff\x01\x02\x03\x04\x16")
                }
                other => panic!("Unexpected normal command: {other:?}"),
            };
            sim.normal_reply = reply;
            return Ok(());
        }
        match sim.state {
            State::Idle => {
                assert_eq!(*payload, usb::padded(b"chiperas"));
                sim.state = State::Erasing;
                sim.erase_reads = 0;
            }
            State::Metadata => {
                assert_eq!(*payload, sim.metadata);
                let polls = sim.erase_reads;
                sim.erase_polls.push(polls);
                sim.state = State::Select;
            }
            State::Prepare => {
                let command = sim.expected_parts()[sim.parts.len()];
                assert_eq!(&payload[..8], command.as_bytes());
                assert_eq!(&payload[8..], &sim.last[8..]);
                sim.section_report_count = if command == "codedata" { 4688 } else { 1808 };
                sim.parts.push(command);
                sim.block_in_sector = 0;
                sim.sector_index = 0;
                sim.state = State::Data;
            }
            State::Data => {
                assert!(timeout >= Duration::from_secs(5));
                if sim.block_in_sector == 0 {
                    let sections = sim.section_report_count / 16;
                    let sector = if sim.sector_index + 1 == sections {
                        0
                    } else {
                        sim.sector_index + 1
                    };
                    let marker = if sim.parts.last() == Some(&"codedata") {
                        1000
                    } else {
                        2000
                    };
                    assert_eq!(u32_at(payload, 0), (marker + sector) as u32);
                    sim.last = *payload;
                    sim.last[8] = 0x55;
                }
                sim.total_reports += 1;
                sim.block_in_sector += 1;
                if sim.block_in_sector == 16 {
                    sim.state = State::Ack;
                }
            }
            State::Finalize => {
                assert_eq!(&payload[..6], b"upinfo");
                assert_eq!(&payload[6..8], &sim.last[6..8]);
                assert_eq!(&payload[8..10], b"ok");
                assert_eq!(&payload[10..], &sim.last[10..]);
                let reports = sim.total_reports;
                assert_eq!(reports, if sim.stage == 0 { 1808 } else { 6496 });
                sim.data_reports.push(reports);
                sim.total_reports = 0;
                sim.kind = if sim.stage == 0 {
                    Kind::Boot
                } else {
                    Kind::Normal
                };
                sim.stage += 1;
                sim.addr += 1;
                sim.parts.clear();
                sim.finalized += 1;
                sim.state = State::Idle;
                return Err(Error::Usb(usb::UsbError::NoDevice));
            }
            state => panic!("Unexpected write in {state:?}"),
        }
        Ok(())
    }

    fn input(&mut self, timeout: Duration) -> Result<Vec<u8>> {
        let mut sim = self.0.borrow_mut();
        if self.1 == Kind::Normal {
            return Ok(sim.normal_reply.to_vec());
        }
        match sim.state {
            State::Erasing => {
                assert_eq!(timeout, Duration::from_millis(6500));
                sim.erase_reads += 1;
                if sim.stage == 0 && sim.erase_reads > 1 && !sim.stale_erase {
                    if sim.erase_reads == 16 {
                        sim.state = State::Metadata;
                    }
                    return Err(Error::Usb(usb::UsbError::Pipe));
                }
                let mut status = usb::padded(b"\x00\x00\x20\x00eras");
                status[8] = if sim.stage == 0 { 16 } else { 30 };
                status[9] = 30;
                if status[8] == 30 {
                    sim.state = State::Metadata;
                }
                Ok(status.to_vec())
            }
            State::Select => {
                sim.state = State::Prepare;
                sim.last = sim.selection();
                Ok(sim.last.to_vec())
            }
            State::Ack => {
                sim.block_in_sector = 0;
                sim.sector_index += 1;
                sim.state = if sim.sector_index * 16 != sim.section_report_count {
                    State::Data
                } else if sim.parts.len() != sim.expected_parts().len() {
                    State::Prepare
                } else {
                    State::Finalize
                };
                let mut ack = sim.last;
                if sim.wrong_ack {
                    ack[127] ^= 1;
                }
                Ok(ack.to_vec())
            }
            state => panic!("Unexpected read in {state:?}"),
        }
    }

    fn set_feature(&mut self, payload: &[u8; 8]) -> Result<()> {
        let mut sim = self.0.borrow_mut();
        assert_eq!(self.1, Kind::Normal);
        assert_eq!(*payload, [0xaa, 1, 2, 3, 4, 0x9a, 0x75, 0xc0]);
        sim.feature_set = true;
        Ok(())
    }

    fn get_feature(&mut self) -> Result<Vec<u8>> {
        let mut sim = self.0.borrow_mut();
        assert!(sim.feature_set);
        sim.kind = Kind::Boot;
        sim.addr += 1;
        Ok(BOOT_ACK.to_vec())
    }
}

// The flash tests use tagged blocks rather than redistribution of the images.
// Real images can independently be checked with `verify-image`.
fn fixture(target: Target) -> (Package, Device, Mock) {
    let mut data = vec![0; MVA_LEN];
    let code_start = SECTOR;
    let const_start = code_start + CODE_LEN.div_ceil(SECTOR) * SECTOR;
    for (offset, len, marker) in [(code_start, CODE_LEN, 1000), (const_start, CONST_LEN, 2000)] {
        for number in 0..len.div_ceil(SECTOR) {
            put_u32(&mut data, offset + number * SECTOR, marker + number as u32);
        }
    }
    let mut metadata = usb::padded(b"cxxx");
    metadata[24..28].copy_from_slice(&[1, 2, 3, 4]);
    let package = Package {
        data,
        metadata,
        code_start,
        const_start,
        target,
    };
    let sim = Simulator::new(&package);
    let device = sim.device();
    (package, device, Mock(Rc::new(RefCell::new(sim))))
}

#[test]
fn installs_after_two_boot_transitions_and_verifies_cbtn() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    let mut actual = vec![];
    let verified = flash(&mut mock, &device, &package, |event| {
        actual.push(event.percent)
    })
    .unwrap();
    assert!(verified.buttons);
    let sim = mock.0.borrow();
    assert_eq!(sim.data_reports, [1808, 6496]);
    assert_eq!(sim.erase_polls, [16, 1]);
    assert!(sim.sleeps.contains(&879) && sim.sleeps.contains(&339));
    assert_eq!(actual.last(), Some(&100));
    assert!(actual.windows(2).all(|window| window[0] <= window[1]));
}

#[test]
fn detects_original_after_restoring_from_associated_flashboot() {
    let (package, _, mut mock) = fixture(Target::Stock);
    let device = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        sim.device()
    };
    let profile = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert_eq!(profile.firmware, Firmware::Stock);
    assert!(!mock.0.borrow().feature_set);
}

#[test]
fn rgb15_can_finish_from_associated_flashboot_after_interruption() {
    let (package, _, mut mock) = fixture(Target::Rgb);
    let boot = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        sim.stage = 1;
        sim.finalized = 1;
        sim.device()
    };
    let result = flash(&mut mock, &boot, &package, |_| {}).unwrap();
    assert_eq!(result.firmware, Firmware::Rgb15);
    assert!(!mock.0.borrow().feature_set);
    assert_eq!(mock.0.borrow().data_reports, [6496]);
}

#[test]
fn wrong_sector_ack_aborts_without_finalizing() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    mock.0.borrow_mut().wrong_ack = true;
    let err = flash(&mut mock, &device, &package, |_| {}).unwrap_err();
    assert!(err.to_string().contains("Wrong acknowledgement"));
    let sim = mock.0.borrow();
    assert_eq!((sim.total_reports, sim.finalized), (16, 0));
}

#[test]
fn stale_erase_status_blocks_metadata() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    mock.0.borrow_mut().stale_erase = true;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("stale erase"));
    let sim = mock.0.borrow();
    assert!(sim.erase_polls.is_empty() && sim.total_reports == 0);
}

#[test]
fn will_not_erase_a_bootloader_on_another_port() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    mock.0.borrow_mut().boot_on_other_port = true;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("original USB port"));
    assert_eq!(mock.0.borrow().state, State::Idle);
}

#[test]
fn reconnect_alone_does_not_prove_the_update() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    mock.0.borrow_mut().return_firmware = Firmware::Stock;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("verification failed"));
}

#[test]
fn boot_reenumeration_accepts_a_new_arrival_or_observed_disconnect_not_a_stale_path() {
    use std::collections::VecDeque;
    struct Reconnect(VecDeque<Option<Device>>);
    impl Adapter for Reconnect {
        fn on_port(&mut self, _: &str) -> Result<Option<Device>> {
            Ok(self.0.pop_front().flatten())
        }
        fn open(&mut self, _: &Device) -> Result<Box<dyn Reports>> {
            panic!("discovery only")
        }
        fn has_buttons(&mut self, _: &Device) -> bool {
            false
        }
        fn delay(&mut self, _: Duration) {}
    }
    let (_, mut boot, _) = fixture(Target::Rgb);
    boot.kind = Kind::Boot;
    boot.generation = 100;
    let mut fresh = boot.clone();
    fresh.generation = 101;
    let mut changed = Reconnect(VecDeque::from([Some(boot.clone()), Some(fresh.clone())]));
    assert_eq!(wait_for(&mut changed, &boot, Kind::Boot, 1).unwrap(), fresh);
    let mut disconnected = Reconnect(VecDeque::from([None, Some(boot.clone())]));
    assert_eq!(
        wait_for(&mut disconnected, &boot, Kind::Boot, 1).unwrap(),
        boot
    );
    let mut stale = Reconnect(VecDeque::from(vec![Some(boot.clone()); 4]));
    assert!(wait_for(&mut stale, &boot, Kind::Boot, 1).is_err());
}

#[test]
fn lin2_is_available_from_rgb15_and_lin1_and_lin1_remains_a_rollback() {
    let rgb15 = Profile {
        firmware: Firmware::Rgb15,
        cbtn: 4,
        buttons: true,
        line_in_route: None,
        interrupt_toggle_fixed: false,
        smooth_brightness: false,
    };
    let lin1 = Profile {
        firmware: Firmware::RgbZones,
        cbtn: 4,
        buttons: true,
        line_in_route: Some(usb::LineInRoute::Both),
        interrupt_toggle_fixed: false,
        smooth_brightness: false,
    };
    let lin2 = Profile {
        interrupt_toggle_fixed: true,
        ..lin1.clone()
    };
    let legacy_zones = Profile {
        line_in_route: None,
        ..lin1.clone()
    };
    let unsupported = Profile {
        firmware: Firmware::Rgb14,
        ..rgb15.clone()
    };
    let smooth = Profile {
        smooth_brightness: true,
        ..lin2.clone()
    };

    assert!(Target::RgbZonesCbtn.permits(&rgb15));
    assert!(Target::RgbZonesCbtn.permits(&lin1));
    assert!(Target::RgbZonesCbtn.permits(&legacy_zones));
    assert!(Target::RgbZonesCbtn.matches(&lin2));
    assert!(!Target::RgbZonesCbtn.matches(&smooth));
    assert!(!Target::RgbZonesCbtn.permits(&lin2));
    assert!(!Target::RgbZonesCbtn.permits(&unsupported));
    assert!(Target::RgbZones.permits(&lin2));
    assert!(Target::RgbZonesCbtnSmooth.permits(&rgb15));
    assert!(Target::RgbZonesCbtnSmooth.permits(&lin1));
    assert!(Target::RgbZonesCbtnSmooth.permits(&legacy_zones));
    assert!(Target::RgbZonesCbtnSmooth.permits(&lin2));
    assert!(Target::RgbZonesCbtnSmooth.matches(&smooth));
    assert!(!Target::RgbZonesCbtnSmooth.matches(&lin2));
    assert!(!Target::RgbZonesCbtnSmooth.permits(&smooth));
    assert!(!Target::RgbZonesCbtnSmooth.permits(&unsupported));
    assert!(Target::RgbZonesCbtnSmooth.permits_recovery());
}

#[test]
fn installs_zones_from_regular_rgb15_and_verifies_the_extended_profile() {
    let (package, device, mut mock) = fixture(Target::RgbZones);
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(result.supports_line_in() && result.buttons);
    let sim = mock.0.borrow();
    assert!(sim.feature_set);
    assert_eq!(sim.data_reports, [1808, 6496]);
}

#[test]
fn zones_install_needs_a_supported_start_and_line_in_after_restart() {
    let (package, device, mut mock) = fixture(Target::RgbZones);
    mock.0.borrow_mut().initial_firmware = Firmware::Stock;
    let err = flash(&mut mock, &device, &package, |_| {}).unwrap_err();
    assert!(err.to_string().contains("supported starting point"));
    assert!(!mock.0.borrow().feature_set);

    let boot = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        sim.device()
    };
    let err = flash(&mut mock, &boot, &package, |_| {}).unwrap_err();
    assert!(err.to_string().contains("Restore RGB+ 1.5"));
    assert_eq!(mock.0.borrow().state, State::Idle);

    let (package, device, mut mock) = fixture(Target::RgbZones);
    // The previous Zones image also reports RZ12; that alone is not enough.
    mock.0.borrow_mut().return_line_in = false;
    let err = flash(&mut mock, &device, &package, |_| {}).unwrap_err();
    assert!(err.to_string().contains("verification failed"));
    assert_eq!(mock.0.borrow().finalized, 2);
}

#[test]
fn updates_legacy_zones_but_does_not_erase_a_verified_line_in_build() {
    let (package, device, mut mock) = fixture(Target::RgbZones);
    mock.0.borrow_mut().initial_firmware = Firmware::RgbZones;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap()
        .supports_line_in());
    assert_eq!(mock.0.borrow().finalized, 2);

    let (package, device, mut mock) = fixture(Target::RgbZones);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.initial_line_in = true;
    }
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap()
        .supports_line_in());
    assert!(!mock.0.borrow().feature_set);
}

#[test]
fn restores_rgb15_from_zones_instead_of_reporting_already_up_to_date() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    mock.0.borrow_mut().initial_firmware = Firmware::RgbZones;
    mock.0.borrow_mut().initial_line_in = true;
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert_eq!(result.firmware, Firmware::Rgb15);
    assert!(result.buttons);
    assert_eq!(mock.0.borrow().finalized, 2);
}

#[test]
fn restoring_rgb15_fails_verification_if_zones_remains_active() {
    let (package, device, mut mock) = fixture(Target::Rgb);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.return_firmware = Firmware::RgbZones;
    }
    let err = flash(&mut mock, &device, &package, |_| {}).unwrap_err();
    assert!(err.to_string().contains("verification failed"));
    assert_eq!(mock.0.borrow().finalized, 2);
}

#[test]
fn lin2_install_requires_lin2_after_update_and_allows_verified_rollback() {
    let (package, device, mut mock) = fixture(Target::RgbZonesCbtn);
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(result.interrupt_toggle_fixed && result.supports_line_in() && result.buttons);
    assert_eq!(mock.0.borrow().data_reports, [1808, 6496]);

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtn);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.initial_line_in = true;
    }
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(result.interrupt_toggle_fixed && result.supports_line_in());

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtn);
    mock.0.borrow_mut().return_fixed = false;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("verification failed"));

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtn);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.initial_line_in = true;
        sim.initial_fixed = true;
    }
    assert!(
        flash(&mut mock, &device, &package, |_| {})
            .unwrap()
            .interrupt_toggle_fixed
    );
    assert!(!mock.0.borrow().feature_set);

    let (package, device, mut mock) = fixture(Target::RgbZones);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.initial_line_in = true;
        sim.initial_fixed = true;
    }
    let restored = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(!restored.interrupt_toggle_fixed && restored.supports_line_in());
    assert_eq!(mock.0.borrow().finalized, 2);
}

#[test]
fn lin2_can_finish_from_the_associated_bootloader_after_interruption() {
    let (package, _, mut mock) = fixture(Target::RgbZonesCbtn);
    let boot = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        sim.stage = 1;
        sim.finalized = 1;
        sim.device()
    };
    let result = flash(&mut mock, &boot, &package, |_| {}).unwrap();
    assert!(result.interrupt_toggle_fixed);
    assert!(!mock.0.borrow().feature_set);
    assert_eq!(mock.0.borrow().data_reports, [6496]);

    let (package, _, mut mock) = fixture(Target::RgbZonesCbtn);
    let selected = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        let before = sim.device();
        sim.boot_on_other_port = true;
        before
    };
    assert!(flash(&mut mock, &selected, &package, |_| {}).is_err());
    assert_eq!(mock.0.borrow().state, State::Idle);
}

#[test]
fn smooth_lin2_updates_regular_lin2_and_verifies_the_s104_marker() {
    let (package, device, mut mock) = fixture(Target::RgbZonesCbtnSmooth);
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(result.interrupt_toggle_fixed && result.supports_line_in());
    assert!(result.smooth_brightness && result.buttons);
    assert_eq!(mock.0.borrow().data_reports, [1808, 6496]);

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtnSmooth);
    {
        let mut sim = mock.0.borrow_mut();
        sim.initial_firmware = Firmware::RgbZones;
        sim.initial_line_in = true;
        sim.initial_fixed = true;
    }
    let result = flash(&mut mock, &device, &package, |_| {}).unwrap();
    assert!(result.smooth_brightness && result.interrupt_toggle_fixed);

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtnSmooth);
    mock.0.borrow_mut().return_smooth = false;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("verification failed"));

    let (package, device, mut mock) = fixture(Target::RgbZonesCbtn);
    mock.0.borrow_mut().return_smooth = true;
    assert!(flash(&mut mock, &device, &package, |_| {})
        .unwrap_err()
        .to_string()
        .contains("verification failed"));
}

#[test]
fn smooth_lin2_can_finish_from_the_associated_bootloader_after_interruption() {
    let (package, _, mut mock) = fixture(Target::RgbZonesCbtnSmooth);
    let boot = {
        let mut sim = mock.0.borrow_mut();
        sim.kind = Kind::Boot;
        sim.stage = 1;
        sim.finalized = 1;
        sim.device()
    };
    let result = flash(&mut mock, &boot, &package, |_| {}).unwrap();
    assert!(result.smooth_brightness && result.interrupt_toggle_fixed);
    assert!(!mock.0.borrow().feature_set);
    assert_eq!(mock.0.borrow().data_reports, [6496]);
}
