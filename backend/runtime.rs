#[cfg(windows)]
use crate::windows::Process as Child;
use crate::{
    error,
    firmware::{self, Package, Target},
    lighting::{Effect, Lighting, LightingFrame, ZoneColors, BUTTON_FLASH_DURATION, ZONE_COUNT},
    usb::{
        self, ButtonEndpoint, Connection, Device, DirectButtons, Firmware, Kind, LineInRoute,
        Profile,
    },
    Error, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(any(target_os = "linux", test))]
use std::env;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(target_os = "linux")]
use std::{
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    process::{Child, Command, Stdio},
};

const FRAME: Duration = Duration::from_millis(34);
const SCAN: Duration = Duration::from_millis(850);
const RELEASE_URL: &str = "https://api.github.com/repos/wopln/FIFINE-SC3-RGB-Plus/releases/latest";

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum ZoneTest {
    Position { index: usize },
    Palette,
}

impl ZoneTest {
    fn colors(self) -> Result<ZoneColors> {
        match self {
            Self::Position { index } => {
                let mut colors = [[0; 3]; ZONE_COUNT];
                let selected = colors.get_mut(index).ok_or_else(|| {
                    error(format!("Choose an RGB zone from 0 to {}", ZONE_COUNT - 1))
                })?;
                *selected = [0, 240, 0];
                Ok(colors)
            }
            Self::Palette => Ok([
                [255, 0, 0],
                [0, 255, 0],
                [0, 0, 255],
                [255, 160, 0],
                [160, 0, 255],
                [0, 255, 255],
                [255, 32, 96],
                [128, 255, 0],
                [48, 96, 255],
                [255, 255, 0],
                [255, 255, 255],
                [255, 0, 255],
            ]),
        }
    }
}

fn profile_detail(profile: &Profile) -> &'static str {
    match profile.firmware {
        Firmware::Stock => "Original Stock V22 · RGB setup required",
        Firmware::Rgb14 => "RGB+ Firmware 1.4 · update available",
        Firmware::Rgb15 if profile.buttons => "RGB+ Firmware 1.5 · CBTN v4 ready",
        Firmware::Rgb15 => "RGB+ Firmware 1.5 · CBTN v4 was not verified",
        Firmware::RgbZones if profile.buttons && profile.smooth_brightness => {
            "RGB Zones · CBTN v4 · 103 brightness steps"
        }
        Firmware::RgbZones if profile.buttons => "RGB Zones · CBTN v4 ready",
        Firmware::RgbZones => "RGB Zones · CBTN v4 was not verified",
        Firmware::Unknown => "SC3 with an unrecognized firmware build",
    }
}

#[derive(Default)]
struct Retry {
    attempts: u8,
    at: Option<Instant>,
    problem: Option<String>,
}

impl Retry {
    fn due(&self, now: Instant) -> bool {
        self.at.is_some_and(|at| now >= at)
    }

    fn defer(&mut self, now: Instant, problem: String) -> bool {
        let changed = self.problem.as_ref() != Some(&problem);
        let delay = 750 * (1u64 << self.attempts.min(3));
        self.attempts = self.attempts.saturating_add(1);
        self.at = Some(now + Duration::from_millis(delay));
        self.problem = Some(problem);
        changed
    }
}

fn retryable_control(err: &Error) -> bool {
    matches!(
        err,
        Error::Usb(
            usb::UsbError::Access
                | usb::UsbError::Busy
                | usb::UsbError::NoDevice
                | usb::UsbError::Io
                | usb::UsbError::Interrupted
                | usb::UsbError::Timeout
                | usb::UsbError::Pipe
        )
    )
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Preset {
    pub name: String,
    pub color: [u8; 3],
    pub brightness: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<Lighting>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Action {
    pub name: String,
    pub path: PathBuf,
}

impl Action {
    fn is_desktop(&self) -> bool {
        cfg!(target_os = "linux") && self.path.extension().is_some_and(|ext| ext == "desktop")
    }

    fn check(&self) -> Result<()> {
        if !self.path.is_absolute() || !self.path.is_file() {
            return Err(error(
                "Choose an existing application or executable by its full path",
            ));
        }
        #[cfg(target_os = "linux")]
        if !self.is_desktop() && self.path.metadata()?.permissions().mode() & 0o111 == 0 {
            return Err(error("The chosen file is not executable"));
        }
        #[cfg(windows)]
        if !self
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk"))
        {
            return Err(error(
                "Choose a Windows application (.exe) or shortcut (.lnk)",
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn launch(&self) -> Result<Child> {
        self.check()?;
        let mut command = if self.is_desktop() {
            let mut launch = Command::new("gio");
            launch.arg("launch").arg(&self.path);
            launch
        } else {
            Command::new(&self.path)
        };
        Ok(command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?)
    }

    #[cfg(windows)]
    fn launch(&self) -> Result<Child> {
        self.check()?;
        crate::windows::launch(&self.path)
    }
}

struct LaunchJob {
    button: char,
    name: String,
    desktop: bool,
    attempt: u64,
    child: Child,
}

fn action_status(button: char, attempt: u64, status: &str, detail: impl Into<String>) {
    send(
        json!({"type":"action_result", "button":button, "attempt":attempt, "status":status, "detail":detail.into()}),
    );
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Language {
    #[default]
    En,
    Ru,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
struct Settings {
    lighting: Lighting,
    presets: Vec<Preset>,
    selected: Option<usize>,
    actions: BTreeMap<char, Action>,
    shortcuts: bool,
    autostart: bool,
    check_updates: bool,
    language: Language,
    line_in_route: LineInRoute,
    recovery_port: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let presets = [
            ("White", [255, 255, 255]),
            ("Red", [255, 0, 0]),
            ("Green", [0, 255, 0]),
            ("Blue", [0, 0, 255]),
            ("Orange", [255, 120, 0]),
            ("Purple", [157, 0, 255]),
        ];
        Self {
            lighting: Lighting::default(),
            presets: presets
                .into_iter()
                .map(|(name, color)| Preset {
                    name: name.into(),
                    color,
                    brightness: 100,
                    lighting: None,
                })
                .collect(),
            selected: None,
            actions: BTreeMap::new(),
            shortcuts: false,
            autostart: false,
            check_updates: true,
            language: Language::default(),
            line_in_route: LineInRoute::default(),
            recovery_port: None,
        }
    }
}

fn config_home() -> PathBuf {
    #[cfg(windows)]
    return crate::windows::config_home();
    #[cfg(target_os = "linux")]
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Invalid settings path"))?;
    fs::create_dir_all(parent)?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes)?;
    #[cfg(target_os = "linux")]
    fs::rename(&temp, path)?;
    #[cfg(windows)]
    crate::windows::replace_file(&temp, path)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn desktop_word(value: &Path) -> Result<String> {
    let path = value
        .to_str()
        .ok_or_else(|| error("The application path must be UTF-8"))?;
    if !value.is_absolute() || path.contains(['\n', '\r']) {
        return Err(error("Invalid path for the desktop entry"));
    }
    let mut escaped = String::new();
    for character in path.chars() {
        match character {
            '\\' => escaped.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                escaped.push_str("\\\\");
                escaped.push(character);
            }
            '%' => escaped.push_str("%%"),
            _ => escaped.push(character),
        }
    }
    Ok(format!("\"{escaped}\""))
}

#[cfg(target_os = "linux")]
fn autostart(
    path: &Path,
    enabled: bool,
    python: Option<&Path>,
    project: Option<&Path>,
    launcher: Option<&Path>,
) -> Result<()> {
    if !enabled {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        }
    }
    let (program, args, project) = if let Some(launcher) = launcher {
        (launcher, "", None)
    } else {
        (
            python.ok_or_else(|| error("Missing autostart command"))?,
            " -m sc3rgb",
            project,
        )
    };
    let program = desktop_word(program)?;
    let workdir = if let Some(project) = project {
        desktop_word(project)?;
        format!("Path={}\n", project.to_string_lossy().replace('\\', "\\\\"))
    } else {
        String::new()
    };
    let text = format!("[Desktop Entry]\nType=Application\nName=FIFINE SC3 RGB+\nExec={program}{args} --start-hidden\n{workdir}Terminal=false\nX-GNOME-Autostart-enabled=true\n");
    atomic_write(path, text.as_bytes())
}

#[cfg(windows)]
fn autostart(
    _: &Path,
    enabled: bool,
    python: Option<&Path>,
    project: Option<&Path>,
    launcher: Option<&Path>,
) -> Result<()> {
    crate::windows::autostart(enabled, python, project, launcher)
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    State,
    Reconnect,
    Preview {
        lighting: Lighting,
    },
    SaveLight {
        lighting: Lighting,
        preset: Option<usize>,
        name: Option<String>,
        add: bool,
    },
    RenamePreset {
        index: usize,
        name: String,
    },
    DeletePreset {
        index: usize,
    },
    SetLighting {
        enabled: bool,
    },
    DefaultLighting,
    IdentifyZone {
        index: usize,
    },
    CompareZoneColors,
    FinishZoneTest,
    SetAction {
        button: char,
        action: Option<Action>,
    },
    TestAction {
        button: char,
    },
    CheckButtonInput,
    SetShortcuts {
        enabled: bool,
    },
    SetAutostart {
        enabled: bool,
        python: Option<PathBuf>,
        project: Option<PathBuf>,
        launcher: Option<PathBuf>,
    },
    SetUpdateCheck {
        enabled: bool,
    },
    SetLanguage {
        language: Language,
    },
    SetLineInRoute {
        route: LineInRoute,
    },
    CheckUpdates,
    PrepareFirmware {
        target: Target,
        path: Option<PathBuf>,
    },
    StartFirmware,
    DiscardFirmware,
    DemoButton {
        button: char,
    },
    Quit,
}

fn send(event: Value) {
    if matches!(
        event["type"].as_str(),
        Some("state" | "button" | "action_result" | "button_diagnostic" | "error" | "note")
    ) {
        crate::trace::record("json.send", || event.clone());
    }
    let mut stdout = io::stdout().lock();
    let _ = serde_json::to_writer(&mut stdout, &event);
    let _ = writeln!(stdout);
    let _ = stdout.flush();
}

fn note(text: impl Into<String>) {
    send(json!({"type":"note","detail":text.into()}));
}

struct Runtime {
    demo: bool,
    settings_path: PathBuf,
    settings: Settings,
    draft: Lighting,
    cur_device: Option<Device>,
    profile: Option<Profile>,
    connection: Option<Connection>,
    raw_buttons: Option<DirectButtons>,
    active_shortcuts: bool,
    shortcut_mode_owned: bool,
    shortcut_retry: Retry,
    control_retry: Retry,
    line_in_problem: Option<String>,
    button_counts: [u64; 4],
    detail: String,
    since: Instant,
    last_frame: Option<LightingFrame>,
    button_flash: Option<(char, Instant)>,
    zone_test: Option<ZoneTest>,
    default_pending: bool,
    lighting_stopped: bool,
    rgb_disabled: bool,
    launches: Vec<LaunchJob>,
    next_attempt: u64,
    prepared: Option<(Device, Package)>,
    update_tx: mpsc::Sender<Value>,
    update_rx: mpsc::Receiver<Value>,
}

impl Runtime {
    fn new(config: PathBuf, demo: bool) -> Self {
        let settings_path = config.join("settings.json");
        let mut settings: Settings = if demo {
            Settings::default()
        } else {
            match fs::read(&settings_path) {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                    note(format!("Could not read settings: {err}"));
                    Settings::default()
                }),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Settings::default(),
                Err(err) => {
                    note(format!("Could not open settings: {err}"));
                    Settings::default()
                }
            }
        };
        settings.lighting.normalize();
        for preset in &mut settings.presets {
            if let Some(lighting) = &mut preset.lighting {
                lighting.normalize();
            }
        }
        let (update_tx, update_rx) = mpsc::channel();
        Self {
            demo,
            settings_path,
            draft: settings.lighting.clone(),
            settings,
            cur_device: None,
            profile: None,
            connection: None,
            raw_buttons: None,
            active_shortcuts: false,
            shortcut_mode_owned: false,
            shortcut_retry: Retry::default(),
            control_retry: Retry::default(),
            line_in_problem: None,
            button_counts: [0; 4],
            detail: "Checking the device".into(),
            since: Instant::now(),
            last_frame: None,
            button_flash: None,
            zone_test: None,
            default_pending: false,
            lighting_stopped: false,
            rgb_disabled: false,
            launches: Vec::new(),
            next_attempt: 0,
            prepared: None,
            update_tx,
            update_rx,
        }
    }

    fn save(&self) -> Result<()> {
        if self.demo {
            return Ok(());
        }
        atomic_write(
            &self.settings_path,
            &serde_json::to_vec_pretty(&self.settings)?,
        )
    }

    fn state(&self) {
        let profile = self.profile.as_ref();
        let zones = profile.is_some_and(|p| p.firmware == Firmware::RgbZones);
        let rgb_available = self.can_prepare(Target::Rgb);
        let recovery = self
            .cur_device
            .as_ref()
            .is_some_and(|d| d.kind == Kind::Boot);
        send(json!({
            "type": "state", "settings": self.settings, "demo": self.demo,
            "hardware": {
                "device": self.cur_device, "connected": self.cur_device.is_some() || self.demo,
                "profile": profile, "rgb": profile.is_some_and(Profile::supports_rgb) && !self.rgb_disabled,
                "shortcuts_active": self.active_shortcuts, "recovery": recovery,
                "button_transport": self.raw_buttons.is_some().then_some(if cfg!(windows) { "windows_hid" } else { "direct_usb" }),
                "shortcut_problem": self.shortcut_retry.problem,
                "lighting_stopped": self.lighting_stopped,
                "zone_count": if self.can_test_zones() { ZONE_COUNT } else { 0 },
                "zone_test": self.zone_test,
                "line_in_available": (self.demo || self.connection.is_some())
                    && profile.is_some_and(Profile::supports_line_in),
                "line_in_problem": self.line_in_problem,
                "update": rgb_available && !zones,
                "restore": self.can_prepare(Target::Stock),
                "zones_install": self.can_prepare(Target::RgbZonesCbtnSmooth)
                    && !profile.is_some_and(|p| p.smooth_brightness),
                "lin1_rollback": self.can_prepare(Target::RgbZones)
                    && profile.is_some_and(|p| p.interrupt_toggle_fixed),
                "zones_rollback": rgb_available && zones,
                "detail": self.detail,
            },
        }));
    }

    fn can_test_zones(&self) -> bool {
        (self.demo || self.connection.is_some())
            && !self.rgb_disabled
            && self.profile.as_ref().is_some_and(Profile::supports_zones)
    }

    fn show_zone_test(&mut self, test: ZoneTest) -> Result<()> {
        if !self.can_test_zones() {
            return Err(error("Connect an SC3 with verified RGB Zones firmware"));
        }
        let colors = test.colors()?;
        if let Some(connection) = &mut self.connection {
            usb::write_zone_colors(connection, &colors)?;
        }
        self.zone_test = Some(test);
        self.button_flash = None;
        self.state();
        Ok(())
    }

    fn finish_zone_test(&mut self) -> Result<()> {
        if self.zone_test.take().is_some() {
            self.last_frame = None;
            // Clear the temporary palette even when the main lighting was stopped.
            self.default_pending = true;
            if let Some(connection) = &mut self.connection {
                usb::default_lighting(connection)?;
            }
            self.default_pending = false;
        }
        Ok(())
    }

    fn disconnect(&mut self) {
        let _ = self.finish_zone_test();
        if self.shortcut_mode_owned {
            if let Some(connection) = &mut self.connection {
                let _ = usb::shortcut_mode(connection, false);
            }
        }
        self.active_shortcuts = false;
        self.shortcut_mode_owned = false;
        self.raw_buttons = None;
        self.shortcut_retry = Retry::default();
        self.connection = None;
        self.profile = None;
        self.line_in_problem = None;
        self.last_frame = None;
        self.button_flash = None;
        self.default_pending = false;
        self.lighting_stopped = false;
        self.rgb_disabled = false;
    }

    fn refresh(&mut self, force: bool) {
        if self.demo {
            self.profile = Some(Profile {
                firmware: Firmware::RgbZones,
                cbtn: 4,
                buttons: true,
                line_in_route: Some(self.settings.line_in_route),
                interrupt_toggle_fixed: true,
                smooth_brightness: true,
            });
            self.detail = "Demo device · simulated USB".into();
            self.active_shortcuts = self.settings.shortcuts;
            self.state();
            return;
        }
        let devices = usb::discover();
        let normal: Vec<_> = devices.iter().filter(|d| d.kind == Kind::Normal).collect();
        let boot = devices.iter().find(|d| {
            d.kind == Kind::Boot && self.settings.recovery_port.as_ref() == Some(&d.port)
        });
        let (selected, detail) = match (normal.as_slice(), boot) {
            ([], Some(boot)) => (Some(boot), "SC3 recovery mode"),
            ([normal], None) => (Some(*normal), "Checking USB"),
            ([], None) if devices.iter().any(|d| d.kind == Kind::Boot) => (
                None,
                "FlashBoot is present on a port not associated with this SC3",
            ),
            ([], None) => (None, "Connect your FIFINE SC3 over USB"),
            _ => (None, "More than one candidate; connect only one SC3"),
        };
        let changed =
            self.cur_device.as_ref() != selected || (selected.is_none() && self.detail != detail);
        if !force && !changed {
            if !(self.connection.is_none() && self.control_retry.due(Instant::now())) {
                if self.recover_shortcuts(false) {
                    self.state();
                }
                return;
            }
        } else {
            self.control_retry = Retry::default();
        }
        self.disconnect();
        self.cur_device = selected.cloned();
        self.detail = detail.into();
        if let Some(device) = selected.filter(|d| d.kind == Kind::Normal) {
            match Connection::open(device).and_then(|mut connection| {
                let profile = usb::probe(&mut connection, usb::has_cbtn_descriptor(device))?;
                Ok((connection, profile))
            }) {
                Ok((connection, profile)) => {
                    self.control_retry = Retry::default();
                    self.detail = profile_detail(&profile).into();
                    if profile.firmware != Firmware::Unknown
                        && self.settings.recovery_port.as_ref() != Some(&device.port)
                    {
                        self.settings.recovery_port = Some(device.port.clone());
                        if let Err(err) = self.save() {
                            note(err.to_string());
                        }
                    }
                    self.connection = Some(connection);
                    self.profile = Some(profile);
                    self.since = Instant::now();
                    if self.profile.as_ref().is_some_and(|p| {
                        p.line_in_route
                            .is_some_and(|active| active != self.settings.line_in_route)
                    }) {
                        let _ = self.apply_line_in_route(self.settings.line_in_route);
                    }
                    self.recover_shortcuts(true);
                }
                Err(err) => {
                    self.detail = usb::friendly(&err);
                    if retryable_control(&err) {
                        self.control_retry
                            .defer(Instant::now(), self.detail.clone());
                    } else {
                        self.control_retry = Retry::default();
                    }
                }
            }
        }
        self.state();
    }

    fn apply_line_in_route(&mut self, route: LineInRoute) -> Result<()> {
        if !self.profile.as_ref().is_some_and(Profile::supports_line_in) {
            return Err(error("Connect an SC3 with Line In routing firmware"));
        }
        if !self.demo {
            let connection = self
                .connection
                .as_mut()
                .ok_or_else(|| error("SC3 control is unavailable"))?;
            let applied = usb::set_line_in_route(connection, route);
            self.line_in_problem = applied.as_ref().err().map(usb::friendly);
            if let Err(err) = &applied {
                self.control_error(err);
            }
            applied?;
        }
        self.profile
            .as_mut()
            .expect("verified profile")
            .line_in_route = Some(route);
        Ok(())
    }

    fn control_error(&mut self, err: &Error) {
        if retryable_control(err) {
            // RGB and Line In share the control handle with shortcut setup.
            // Recover a transient failure even when shortcuts are disabled.
            self.raw_buttons = None;
            self.active_shortcuts = false;
            self.rgb_disabled = true;
            self.connection = None;
            self.button_flash = None;
            self.last_frame = None;
            self.detail = usb::friendly(err);
            self.control_retry
                .defer(Instant::now(), self.detail.clone());
        }
    }

    fn configure_shortcuts(&mut self) -> Result<()> {
        if !self.settings.shortcuts {
            self.button_flash = None;
        }
        if self.demo {
            self.active_shortcuts = self.settings.shortcuts;
            return Ok(());
        }
        if !self.settings.shortcuts {
            self.active_shortcuts = false;
            let result = if self.shortcut_mode_owned {
                if let Some(connection) = &mut self.connection {
                    usb::shortcut_mode(connection, false)
                } else {
                    Ok(())
                }
            } else {
                Ok(())
            };
            self.raw_buttons = None;
            result?;
            self.shortcut_mode_owned = false;
            return Ok(());
        }
        if self.active_shortcuts {
            return Ok(());
        }
        let Some(profile) = self.profile.as_mut().filter(|p| p.current()) else {
            return Ok(());
        };
        let Some((device, connection)) = self.cur_device.as_ref().zip(self.connection.as_mut())
        else {
            return Ok(());
        };
        // Open and verify MI_03 before arming the firmware's shortcut mode.
        // The Linux transport also prepares its host-side DATA0 sequence.
        let endpoint = ButtonEndpoint::open(device, profile)?;
        usb::shortcut_mode(connection, false)?;
        self.shortcut_mode_owned = false;
        endpoint.drain()?;
        let start = usb::shortcut_mode(connection, true)
            .and_then(|()| usb::verify_shortcut_mode(connection))
            .and_then(|()| endpoint.listen());
        let buttons = match start {
            Ok(buttons) => buttons,
            Err(err) => {
                self.shortcut_mode_owned = usb::shortcut_mode(connection, false).is_err();
                return Err(err);
            }
        };
        self.shortcut_mode_owned = true;
        self.raw_buttons = Some(buttons);
        profile.buttons = true;
        self.detail = profile_detail(profile).into();
        self.active_shortcuts = true;
        Ok(())
    }

    fn shortcut_error(&mut self, err: Error) -> bool {
        let reopen = retryable_control(&err);
        let detail = usb::friendly(&err);
        self.raw_buttons = None;
        self.active_shortcuts = false;
        self.button_flash = None;
        if reopen {
            // The control handle itself is stale. The next scan will reopen
            // it even if the kernel still reports the same USB address.
            self.connection = None;
            self.control_retry.defer(Instant::now(), detail.clone());
        }
        self.shortcut_retry.defer(Instant::now(), detail)
    }

    fn recover_shortcuts(&mut self, force: bool) -> bool {
        let Some(profile) = self.profile.as_mut().filter(|p| p.current()) else {
            return false;
        };
        let mut updated = false;
        if !profile.buttons
            && self
                .cur_device
                .as_ref()
                .is_some_and(usb::has_cbtn_descriptor)
        {
            profile.buttons = true;
            self.detail = profile_detail(profile).into();
            updated = true;
        }
        if !self.settings.shortcuts
            || self.active_shortcuts
            || self.connection.is_none()
            || (!force && !self.shortcut_retry.due(Instant::now()))
        {
            return updated;
        }
        match self.configure_shortcuts() {
            Ok(()) => {
                self.shortcut_retry = Retry::default();
                true
            }
            Err(err) => self.shortcut_error(err) || updated,
        }
    }

    fn pad(&mut self, button: char) {
        crate::trace::record("Runtime.pad", || {
            json!({
                "button": button, "shortcuts_active": self.active_shortcuts,
                "shortcuts": self.settings.shortcuts, "action": self.settings.actions.get(&button),
            })
        });
        if !matches!(button, 'A' | 'B' | 'C' | 'D') || !self.active_shortcuts {
            return;
        }
        if self.zone_test.is_none()
            && self.draft.enabled
            && !self.lighting_stopped
            && self.draft.effect == Effect::ButtonFlash
        {
            self.button_flash = Some((button, Instant::now()));
        }
        let count = &mut self.button_counts[button as usize - 'A' as usize];
        *count = count.saturating_add(1);
        send(json!({"type":"button","button":button,"count":*count}));
        if self.settings.actions.contains_key(&button) {
            let _ = self.run_action(button);
        }
    }

    fn run_action(&mut self, button: char) -> Result<()> {
        crate::trace::record("Runtime.run_action", || {
            json!({
                "button": button, "next_attempt": self.next_attempt.saturating_add(1),
                "action": self.settings.actions.get(&button), "demo": self.demo,
            })
        });
        if !matches!(button, 'A'..='D') {
            return Err(error("Invalid CUSTOM button"));
        }
        self.next_attempt = self.next_attempt.saturating_add(1);
        let attempt = self.next_attempt;
        let Some(action) = self.settings.actions.get(&button) else {
            action_status(button, attempt, "failed", "Choose an app first.");
            return Ok(());
        };
        if self.demo {
            action_status(
                button,
                attempt,
                "ok",
                format!("Demo · would launch {}", action.name),
            );
            return Ok(());
        }
        match action.launch() {
            Ok(child) => {
                let desktop = action.is_desktop();
                let description = if desktop { "Launching" } else { "Started" };
                action_status(
                    button,
                    attempt,
                    if desktop { "pending" } else { "ok" },
                    format!("{description} {}", action.name),
                );
                self.launches.push(LaunchJob {
                    button,
                    attempt,
                    name: action.name.clone(),
                    desktop,
                    child,
                });
            }
            Err(err) => action_status(button, attempt, "failed", format!("{}: {err}", action.name)),
        }
        Ok(())
    }

    fn tick(&mut self) {
        if let Some(buttons) = self.raw_buttons.take() {
            match buttons.collect(|button| self.pad(button)) {
                Ok(()) => self.raw_buttons = Some(buttons),
                Err(err) => {
                    self.shortcut_error(err);
                    self.state();
                }
            }
        }
        if self.zone_test.is_none()
            && self.profile.as_ref().is_some_and(Profile::supports_rgb)
            && !self.rgb_disabled
        {
            let flash = self
                .button_flash
                .map(|(button, received)| (button, received.elapsed()));
            if flash.is_some_and(|(_, age)| age >= BUTTON_FLASH_DURATION) {
                self.button_flash = None;
            }
            let frame = self.draft.frame(
                self.profile.as_ref().is_some_and(Profile::supports_zones),
                self.since.elapsed().as_secs_f64(),
                flash,
            );
            let write = if self.default_pending {
                self.default_pending = false;
                self.last_frame = None;
                self.connection
                    .as_mut()
                    .map(|connection| usb::default_lighting(connection))
            } else if !self.lighting_stopped && self.last_frame != Some(frame) {
                self.last_frame = Some(frame);
                if self.draft.effect.is_zone_animation() {
                    let effect = self.draft.effect;
                    let event = match frame {
                        LightingFrame::Global(color) => {
                            json!({"type":"animation_frame","effect":effect,"color":color})
                        }
                        LightingFrame::Zones(colors) => {
                            json!({"type":"animation_frame","effect":effect,"colors":colors})
                        }
                    };
                    send(event);
                } else if self.demo {
                    let event = match frame {
                        LightingFrame::Global(color) => json!({"type":"demo_color","color":color}),
                        LightingFrame::Zones(colors) => {
                            json!({"type":"demo_zone_colors","colors":colors})
                        }
                    };
                    send(event);
                }
                self.connection
                    .as_mut()
                    .map(|connection| usb::write_lighting(connection, frame))
            } else {
                None
            };
            if let Some(Err(err)) = write {
                self.rgb_disabled = true;
                self.control_error(&err);
                note(usb::friendly(&err));
                self.state();
            }
        }
        self.launches.retain_mut(|job| match job.child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) if status.success() => {
                if job.desktop {
                    action_status(
                        job.button,
                        job.attempt,
                        "ok",
                        format!("Desktop accepted {}", job.name),
                    );
                }
                false
            }
            Ok(Some(status)) => {
                action_status(
                    job.button,
                    job.attempt,
                    "failed",
                    format!(
                        "{}: {} returned {status}",
                        job.name,
                        if job.desktop {
                            "gio launch"
                        } else {
                            "application"
                        }
                    ),
                );
                false
            }
            Err(err) => {
                action_status(
                    job.button,
                    job.attempt,
                    "failed",
                    format!("{}: {err}", job.name),
                );
                false
            }
        });
        while let Ok(event) = self.update_rx.try_recv() {
            send(event);
        }
    }

    fn check_button_input(&mut self) -> Result<()> {
        let snapshot = if self.demo {
            usb::ButtonStatus {
                counter: self.button_counts.iter().sum::<u64>() as u16,
                button: None,
                enabled: self.active_shortcuts,
            }
        } else {
            if !self.profile.as_ref().is_some_and(Profile::current) {
                return Err(error("Connect an SC3 with verified CBTN v4 firmware"));
            }
            let connection = self
                .connection
                .as_mut()
                .ok_or_else(|| error("SC3 control is unavailable"))?;
            usb::button_status(connection)?
        };
        // Account for events already delivered by the reader. The snapshot's
        // last-key field is never passed to pad(): repeated snapshots cannot launch.
        self.tick();
        send(
            json!({"type":"button_diagnostic", "counter":snapshot.counter,
            "button":snapshot.button, "enabled":snapshot.enabled,
            "received":self.button_counts.iter().sum::<u64>()}),
        );
        Ok(())
    }

    fn check_updates(&self) {
        let tx = self.update_tx.clone();
        thread::spawn(move || {
            let result = firmware::download(RELEASE_URL, 512_000).and_then(|bytes| {
                let release: Value = serde_json::from_slice(&bytes)?;
                let tag = release
                    .get("tag_name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| error("Release has no version"))?;
                Ok(format!(
                    "Upstream RGB+ {tag} · this application is updated separately"
                ))
            });
            let _ = tx.send(json!({"type":"update_check","detail":result.unwrap_or_else(|err| err.to_string())}));
        });
    }

    fn can_prepare(&self, target: Target) -> bool {
        !self.demo
            && self
                .cur_device
                .as_ref()
                .is_some_and(|device| match device.kind {
                    Kind::Boot => target.permits_recovery(),
                    Kind::Normal => {
                        self.connection.is_some()
                            && self.profile.as_ref().is_some_and(|p| target.permits(p))
                    }
                })
    }

    fn prepare(&mut self, target: Target, path: Option<PathBuf>) -> Result<()> {
        self.prepared = None;
        let Some(device) = self.cur_device.clone() else {
            return Err(error("Connect a compatible FIFINE SC3 first"));
        };
        if !self.can_prepare(target) {
            return Err(error(
                "The connected SC3 is not eligible for this operation",
            ));
        }
        let detail = if matches!(target, Target::RgbZones | Target::RgbZonesCbtn) && path.is_none()
        {
            "Downloading verified RGB Zones firmware"
        } else {
            "Validating the firmware package"
        };
        send(json!({"type":"progress","percent":0,"detail":detail}));
        let package = Package::open(target, path.as_deref())?;
        send(json!({"type":"prepared","summary":package.summary(),"target":target.label()}));
        self.prepared = Some((device, package));
        Ok(())
    }

    fn flash(&mut self) -> Result<()> {
        let (device, package) = self
            .prepared
            .take()
            .ok_or_else(|| error("Check the firmware package before writing"))?;
        if self.cur_device.as_ref() != Some(&device) {
            return Err(error("The selected SC3 changed during preparation"));
        }
        let mut io = firmware::System;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let dir = self
            .settings_path
            .parent()
            .expect("settings directory")
            .join("logs");
        let log_path = dir.join(format!("firmware-{stamp}.log"));
        fs::create_dir_all(&dir)?;
        let mut log = fs::File::create(&log_path)?;
        writeln!(log, "{}\nUSB port: {}", package.summary(), device.port)?;
        self.disconnect();
        let result = firmware::flash(&mut io, &device, &package, |event| {
            let _ = writeln!(log, "{:3}% {}", event.percent, event.detail);
            let _ = log.flush();
            send(json!({"type":"progress","percent":event.percent,"detail":event.detail}));
        });
        self.refresh(true);
        match result {
            Ok(_) => {
                send(
                    json!({"type":"firmware_done","detail":format!("{} verified", package.target.label())}),
                );
                Ok(())
            }
            Err(err) => {
                let detail = usb::friendly(&err);
                let _ = writeln!(log, "ERROR {detail}");
                Err(error(format!("{detail}\nLog: {}", log_path.display())))
            }
        }
    }

    fn set_draft(&mut self, lighting: Lighting) {
        if lighting.effect != self.draft.effect || lighting.speeds != self.draft.speeds {
            self.since = Instant::now();
        }
        if lighting.effect != self.draft.effect {
            self.last_frame = None;
        }
        if lighting.effect != self.draft.effect || !lighting.enabled {
            self.button_flash = None;
        }
        self.draft = lighting;
    }

    fn handle(&mut self, request: Request) -> Result<bool> {
        match request {
            Request::State => self.state(),
            Request::Reconnect => self.refresh(true),
            Request::Preview { mut lighting } => {
                lighting.normalize();
                self.set_draft(lighting);
                if self.lighting_stopped {
                    self.lighting_stopped = false;
                    self.default_pending = false;
                    self.state();
                }
            }
            Request::SaveLight {
                mut lighting,
                preset,
                name,
                add,
            } => {
                lighting.normalize();
                self.settings.selected = if add || preset.is_none() {
                    let default = if let Some(label) = lighting.effect.preset_label() {
                        label.into()
                    } else {
                        let [r, g, b] = lighting.color;
                        format!("#{r:02X}{g:02X}{b:02X}")
                    };
                    self.settings.presets.push(Preset {
                        name: name.filter(|n| !n.trim().is_empty()).unwrap_or(default),
                        color: lighting.color,
                        brightness: lighting.brightness,
                        lighting: Some(lighting.clone()),
                    });
                    Some(self.settings.presets.len() - 1)
                } else if let Some(index) = preset {
                    let item = self
                        .settings
                        .presets
                        .get_mut(index)
                        .ok_or_else(|| error("The preset was removed"))?;
                    item.color = lighting.color;
                    item.brightness = lighting.brightness;
                    item.lighting = Some(lighting.clone());
                    if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
                        item.name = name;
                    }
                    Some(index)
                } else {
                    None
                };
                self.settings.lighting = lighting.clone();
                self.set_draft(lighting);
                // Apply can run before the UI's debounced preview reaches the backend.
                self.lighting_stopped = false;
                self.default_pending = false;
                self.save()?;
                self.state();
                note("Lighting saved");
            }
            Request::DeletePreset { index } => {
                if index >= self.settings.presets.len() {
                    return Err(error("Preset not found"));
                }
                self.settings.presets.remove(index);
                self.settings.selected = self.settings.selected.and_then(|i| match i.cmp(&index) {
                    std::cmp::Ordering::Greater => Some(i - 1),
                    std::cmp::Ordering::Less => Some(i),
                    std::cmp::Ordering::Equal => None,
                });
                self.save()?;
                self.state();
                note("Preset deleted");
            }
            Request::RenamePreset { index, name } => {
                if name.trim().is_empty() {
                    return Err(error("The preset needs a name"));
                }
                self.settings
                    .presets
                    .get_mut(index)
                    .ok_or_else(|| error("Preset not found"))?
                    .name = name;
                self.save()?;
                self.state();
            }
            Request::SetLighting { enabled } => {
                self.draft.enabled = enabled;
                self.settings.lighting.enabled = enabled;
                self.default_pending = false;
                self.lighting_stopped = false;
                self.last_frame = None;
                self.button_flash = None;
                self.save()?;
                self.state();
            }
            Request::DefaultLighting => {
                if !self.profile.as_ref().is_some_and(Profile::supports_rgb) {
                    note("RGB setup required");
                    return Ok(true);
                }
                self.zone_test = None;
                self.default_pending = true;
                self.lighting_stopped = true;
                self.button_flash = None;
                self.state();
                note("FIFINE lighting restored");
            }
            Request::IdentifyZone { index } => self.show_zone_test(ZoneTest::Position { index })?,
            Request::CompareZoneColors => self.show_zone_test(ZoneTest::Palette)?,
            Request::FinishZoneTest => {
                self.finish_zone_test()?;
                self.state();
            }
            Request::SetAction { button, action } => {
                if !matches!(button, 'A' | 'B' | 'C' | 'D') {
                    return Err(error("Invalid CUSTOM button"));
                }
                if let Some(action) = action {
                    action.check()?;
                    self.settings.actions.insert(button, action);
                } else {
                    self.settings.actions.remove(&button);
                }
                self.save()?;
                self.state();
            }
            Request::TestAction { button } => self.run_action(button)?,
            Request::CheckButtonInput => self.check_button_input()?,
            Request::SetShortcuts { enabled } => {
                self.settings.shortcuts = enabled;
                self.save()?;
                self.shortcut_retry = Retry::default();
                let result = if enabled && !self.demo {
                    self.recover_shortcuts(true);
                    Ok(())
                } else {
                    self.configure_shortcuts()
                };
                self.state();
                result?;
            }
            Request::SetAutostart {
                enabled,
                python,
                project,
                launcher,
            } => {
                if !self.demo {
                    autostart(
                        &config_home().join("autostart/fifine-sc3-rgb-plus.desktop"),
                        enabled,
                        python.as_deref(),
                        project.as_deref(),
                        launcher.as_deref(),
                    )?;
                }
                self.settings.autostart = enabled;
                self.save()?;
                self.state();
            }
            Request::SetUpdateCheck { enabled } => {
                self.settings.check_updates = enabled;
                self.save()?;
                self.state();
            }
            Request::SetLanguage { language } => {
                let previous = std::mem::replace(&mut self.settings.language, language);
                if let Err(err) = self.save() {
                    self.settings.language = previous;
                    return Err(err);
                }
                self.state();
            }
            Request::SetLineInRoute { route } => {
                let result = self.apply_line_in_route(route).and_then(|()| {
                    self.settings.line_in_route = route;
                    self.save()
                });
                self.state();
                result?;
            }
            Request::CheckUpdates => self.check_updates(),
            Request::PrepareFirmware { target, path } => self.prepare(target, path)?,
            Request::StartFirmware => self.flash()?,
            Request::DiscardFirmware => self.prepared = None,
            Request::DemoButton { button } if self.demo => self.pad(button),
            Request::DemoButton { .. } => {
                return Err(error(
                    "Demo button simulation is unavailable in hardware mode",
                ))
            }
            Request::Quit => return Ok(false),
        }
        Ok(true)
    }
}

pub fn serve(demo: bool) -> Result<()> {
    let config = config_home().join("sc3-rgb-plus");
    let _lock = if demo {
        None
    } else {
        fs::create_dir_all(&config)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(config.join("controller.lock"))?;
        // The lock is released by the kernel if the process exits.
        #[cfg(target_os = "linux")]
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(error("Another FIFINE SC3 RGB+ instance is running"));
        }
        #[cfg(windows)]
        crate::windows::lock(&lock)?;
        Some(lock)
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut runtime = Runtime::new(config, demo);
    runtime.refresh(true);
    let mut next_scan = Instant::now() + SCAN;
    let mut next_frame = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(15)) {
            Ok(line) => {
                if !line.contains("\"preview\"") {
                    crate::trace::record("json.receive", || json!({"request": line}));
                }
                let request = serde_json::from_str::<Request>(&line);
                let firmware_operation = matches!(
                    request,
                    Ok(Request::PrepareFirmware { .. } | Request::StartFirmware)
                );
                match request
                    .map_err(Into::into)
                    .and_then(|request| runtime.handle(request))
                {
                    Ok(true) => (),
                    Ok(false) => break,
                    Err(err) => {
                        send(
                            json!({"type":if firmware_operation { "firmware_error" } else { "error" },"detail":usb::friendly(&err)}),
                        );
                        if !firmware_operation {
                            runtime.state();
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        if now >= next_scan {
            if !demo {
                runtime.refresh(false);
            }
            next_scan = now + SCAN;
        }
        if now >= next_frame {
            runtime.tick();
            next_frame = now + FRAME;
        }
    }
    runtime.disconnect();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_control_errors_reconnect_without_requiring_shortcuts_or_a_new_device_path() {
        for shortcuts in [true, false] {
            let mut runtime = Runtime::new(env::temp_dir(), true);
            runtime.settings.shortcuts = shortcuts;
            runtime.active_shortcuts = shortcuts;
            runtime.draft.color = [3, 7, 19];
            runtime.settings.line_in_route = LineInRoute::Headphones;
            runtime.last_frame = Some(LightingFrame::Global([3, 7, 19]));
            runtime.control_error(&usb::UsbError::Io.into());
            assert!(!runtime.active_shortcuts && runtime.rgb_disabled);
            assert!(runtime.connection.is_none() && runtime.last_frame.is_none());
            assert!(runtime
                .control_retry
                .due(Instant::now() + Duration::from_secs(1)));
            assert_eq!(runtime.draft.color, [3, 7, 19]);
            assert_eq!(runtime.settings.line_in_route, LineInRoute::Headphones);
            assert_eq!(runtime.settings.shortcuts, shortcuts);
        }
    }

    #[test]
    fn shortcut_reader_failure_clears_active_state_and_allows_a_new_session() {
        let mut runtime = Runtime::new(env::temp_dir(), true);
        runtime.settings.shortcuts = true;
        runtime.configure_shortcuts().unwrap();
        runtime.pad('A');
        runtime.pad('A');
        assert_eq!(runtime.button_counts, [2, 0, 0, 0]);
        runtime.shortcut_error(usb::UsbError::NoDevice.into());
        runtime.pad('A');
        assert_eq!(runtime.button_counts, [2, 0, 0, 0]);
        assert!(!runtime.active_shortcuts && runtime.shortcut_retry.at.is_some());
        runtime.configure_shortcuts().unwrap();
        runtime.pad('A');
        assert_eq!(runtime.button_counts, [3, 0, 0, 0]);
        runtime.settings.shortcuts = false;
        runtime.configure_shortcuts().unwrap();
        runtime.pad('D');
        assert_eq!(runtime.button_counts, [3, 0, 0, 0]);
    }

    #[test]
    fn language_and_line_in_have_legacy_defaults_and_survive_a_settings_reload() {
        let old: Settings = serde_json::from_str(r#"{"check_updates":false}"#).unwrap();
        assert!(matches!(old.language, Language::En));
        assert_eq!(old.line_in_route, LineInRoute::Both);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("sc3-language-{}-{stamp}", std::process::id()));
        let mut runtime = Runtime::new(path.clone(), false);
        runtime.settings = old;
        runtime.settings.language = Language::Ru;
        runtime.settings.line_in_route = LineInRoute::UsbMic;
        runtime.save().unwrap();
        let reopened = Runtime::new(path.clone(), false);
        fs::remove_dir_all(path).unwrap();
        assert!(matches!(reopened.settings.language, Language::Ru));
        assert_eq!(reopened.settings.line_in_route, LineInRoute::UsbMic);
        assert!(!reopened.settings.check_updates);
    }

    #[test]
    fn identifies_each_of_the_twelve_zones_and_sends_simultaneous_colors() {
        struct Capture([u8; 256]);
        impl usb::Reports for Capture {
            fn output(&mut self, report: &[u8; 256], _: Duration) -> Result<()> {
                self.0 = *report;
                Ok(())
            }
            fn input(&mut self, _: Duration) -> Result<Vec<u8>> {
                panic!("unexpected read")
            }
            fn set_feature(&mut self, _: &[u8; 8]) -> Result<()> {
                panic!("unexpected feature report")
            }
            fn get_feature(&mut self) -> Result<Vec<u8>> {
                panic!("unexpected feature report")
            }
        }
        let mut link = Capture([0; 256]);
        for index in 0..12 {
            let colors = ZoneTest::Position { index }.colors().unwrap();
            usb::write_zone_colors(&mut link, &colors).unwrap();
            assert_eq!(&link.0[..5], b"\xa5\x5a\xfc\x25\x05");
            assert_eq!(link.0[41], 0x16);
            assert!(link.0[42..].iter().all(|&byte| byte == 0));
            for (position, rbg) in link.0[5..41].as_chunks::<3>().0.iter().enumerate() {
                let expected = [0, 0, if position == index { 240 } else { 0 }];
                assert_eq!(*rbg, expected);
            }
        }
        assert!(ZoneTest::Position { index: 12 }.colors().is_err());
        usb::write_zone_colors(&mut link, &ZoneTest::Palette.colors().unwrap()).unwrap();
        assert_eq!(&link.0[5..14], &[255, 0, 0, 0, 0, 255, 0, 255, 0]);
        assert_eq!(
            link.0[5..41]
                .as_chunks::<3>()
                .0
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            12
        );
    }

    #[test]
    fn repeated_failures_wait_longer_before_rearming_the_same_usb_connection() {
        let mut retry = Retry::default();
        let now = Instant::now();
        assert!(!retry.due(now));
        assert!(retry.defer(now, "HID stream closed".into()));
        let first = now + Duration::from_millis(750);
        assert!(!retry.due(first - Duration::from_millis(1)));
        assert!(retry.due(first));
        assert!(!retry.defer(first, "HID stream closed".into()));
        assert!(!retry.due(first + Duration::from_millis(750)));
        assert!(retry.due(first + Duration::from_millis(1500)));
        assert!(retry.defer(
            first + Duration::from_millis(1500),
            "Waiting for ACL".into()
        ));
        assert_eq!(retry.problem.as_deref(), Some("Waiting for ACL"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn installed_autostart_uses_the_stable_launcher_and_can_be_removed() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "sc3-autostart-{}-{stamp}.desktop",
            std::process::id()
        ));
        let launcher = Path::new("/home/sample/Applications/SC3 RGB+.AppImage");
        autostart(&path, true, None, None, Some(launcher)).unwrap();
        let entry = fs::read_to_string(&path).unwrap();
        autostart(&path, false, None, None, None).unwrap();
        assert!(!path.exists());
        let command = r#"Exec="/home/sample/Applications/SC3 RGB+.AppImage" --start-hidden"#;
        assert!(entry.lines().any(|line| line == command));
        assert!(!entry.lines().any(|line| line.starts_with("Path=")));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn desktop_launch_can_be_repeated_and_reports_a_missing_exec() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("sc3-test-{}-{stamp}.desktop", std::process::id()));
        let action = Action {
            name: "SC3 launch test".into(),
            path,
        };
        fs::write(
            &action.path,
            "[Desktop Entry]\nType=Application\nName=SC3 launch test\nExec=/usr/bin/true\n",
        )
        .unwrap();
        let first = action
            .launch()
            .and_then(|mut child| Ok(child.wait()?.success()));
        let second = action
            .launch()
            .and_then(|mut child| Ok(child.wait()?.success()));
        fs::write(&action.path, "[Desktop Entry]\nType=Application\nName=SC3 launch test\nExec=/nonexistent/sc3-test-command\n").unwrap();
        let invalid = action
            .launch()
            .and_then(|mut child| Ok(child.wait()?.success()));
        fs::remove_file(&action.path).unwrap();
        assert!(first.unwrap() && second.unwrap());
        assert!(!invalid.unwrap());
    }
}
