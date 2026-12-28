from __future__ import annotations

import argparse
import configparser
import hashlib
import json
import os
import shlex
import shutil
import sys
from copy import deepcopy
from pathlib import Path

from PySide6.QtCore import (
    QEvent, QObject, QProcess, QRegularExpression, QSignalBlocker, QStandardPaths, Qt, QTimer, QUrl, Signal,
)
from PySide6.QtGui import QColor, QDesktopServices, QIcon, QPixmap, QRegularExpressionValidator
from PySide6.QtNetwork import QLocalServer, QLocalSocket
from PySide6.QtWidgets import (
    QApplication, QButtonGroup, QColorDialog, QComboBox, QDialog, QFileDialog, QGridLayout, QHBoxLayout, QInputDialog, QLineEdit,
    QListWidget, QListWidgetItem, QMainWindow, QMenu, QMessageBox, QScrollArea, QSizeGrip,
    QSizePolicy, QSlider, QStackedWidget, QSystemTrayIcon, QToolButton,
    QVBoxLayout, QWidget,
)

from . import __version__
from .i18n import from_backend, localize, localize_detail, retranslate, set_language, tr
from .widgets import ASSETS, ZONE_NAMES, ColorWheel, FirmwareDialog, MixerPreview, Toggle, ZoneTestDialog, button, card, label, menu_action, rule

NAME = "FIFINE SC3 RGB+"
PROJECT_URL = "https://github.com/4eloveek/fifine-sc3-rgb-plus-linux"
PROJECT = Path(__file__).resolve().parents[1]
WINDOWS = sys.platform == "win32"
BACKEND_NAME = "sc3-rgb-backend.exe" if WINDOWS else "sc3-rgb-backend"
EFFECTS = (("static", "Static"), ("breathing", "Breathing"), ("rainbow", "Rainbow"),
           ("pulse", "Pulse"), ("color_cycle", "Color Cycle"))
MORE_ANIMATED_EFFECTS = (("two_tone_fade", "Two-tone Fade"), ("two_tone_switch", "Two-tone Switch"),
                        ("double_flash", "Double Flash"), ("candle", "Candle"))
ZONE_EFFECT = "rgb_zones"
PRIMARY_ZONE = ZONE_NAMES.index("CUSTOM A")
ZONE_ANIMATIONS = (("rainbow_wave", "Rainbow Wave"), ("matrix", "Matrix"),
                   ("ripple", "Ripple"), ("color_matrix", "Color Matrix"))
ANIMATION_HINTS = {
    "rainbow_wave": "Rainbow colors sweep around the buttons.",
    "matrix": "Green drops fall down the panel, leaving a fading trail.",
    "ripple": "A wave in the selected color spreads from the center.",
    "color_matrix": "All buttons stay lit in different colors, fading smoothly to each new palette.",
}
MORE_EFFECTS = MORE_ANIMATED_EFFECTS + (("button_flash", "Button Flash"), (ZONE_EFFECT, "RGB Zones")) + ZONE_ANIMATIONS
SPEED_INDEX = {code: index for index, (code, _) in enumerate(EFFECTS[1:] + MORE_ANIMATED_EFFECTS + ZONE_ANIMATIONS)}
FIXED_ZONE_PALETTES = {"rainbow_wave", "matrix", "color_matrix"}
TWO_TONE = {"two_tone_fade", "two_tone_switch"}
LINE_IN_ROUTES = (("both", "Headphones and USB microphone"),
                  ("headphones", "Headphones only"), ("usb_mic", "USB microphone only"))
DEFAULT_LIGHT = {
    "color": [255, 120, 0], "brightness": 100, "effect": "static", "speeds": [50] * len(SPEED_INDEX),
    "enabled": True, "secondary_color": [0, 128, 255],
    "button_colors": [[255, 59, 48], [52, 199, 89], [0, 122, 255], [175, 82, 222]],
    "zone_colors": [[255, 120, 0] for _ in ZONE_NAMES],
    "zone_brightness": [100] * len(ZONE_NAMES),
}

THEME = """
QWidget { color: #f1f1f1; font-family: 'Noto Sans'; font-size: 13px; }
QMainWindow, QDialog, QMessageBox { background: #060606; }
QWidget#root { background: #000; border: 1px solid #2c2c2c; }
QFrame#card, QFrame#footer { background: #0c0c0c; border: 1px solid #262626; border-radius: 15px; }
QFrame#subcard { background: #101010; border: 1px solid #303030; border-radius: 11px; }
QFrame#rule { background: #282828; }
QLabel#heading { font-size: 22px; font-weight: 650; }
QLabel#section { font-size: 15px; font-weight: 650; }
QLabel#secondary { color: #b5b5b5; }
QLabel#muted { color: #858585; font-size: 11px; }
QLabel#accent { color: @accent; font-weight: 650; }
QPushButton, QToolButton { background: #141414; border: 1px solid #363636; border-radius: 8px; padding: 8px 13px; }
QPushButton:hover, QToolButton:hover { background: #202020; border-color: #5a5a5a; }
QPushButton:focus, QToolButton:focus, QLineEdit:focus, QComboBox:focus { border-color: @accent; }
QPushButton:checked { background: #24201b; border-color: @accent; }
QPushButton:disabled { color: #737373; background: #131313; border-color: #242424; }
QPushButton#primary { background: @accent; border: 1px solid @accent; color: @contrast; font-weight: 650; }
QPushButton#primary:hover { background: @light; }
QPushButton#apply, QPushButton#stop { font-size: 20px; font-weight: 650; border-radius: 12px; }
QPushButton#apply { background: @accent; border-color: @light; color: @contrast; }
QPushButton#apply:hover { background: @light; }
QPushButton#reconnect, QPushButton#sidebar, QPushButton#titlebar { background: transparent; border: 1px solid transparent; }
QPushButton#reconnect { color: @accent; }
QPushButton#sidebar { text-align: left; font-weight: 650; }
QPushButton#titlebar { padding: 1px; font-size: 16px; }
QPushButton#reconnect:hover, QPushButton#sidebar:hover, QPushButton#titlebar:hover { background: #202020; }
QPushButton#effect { font-size: 12px; padding: 5px 5px; }
QPushButton#compact { padding: 5px 7px; }
QToolButton#moreEffects { font-size: 12px; padding: 4px 11px; }
QToolButton#moreEffects::menu-indicator { width: 0; }
QLineEdit { border: 1px solid #383838; border-radius: 9px; background: #0b0b0b; padding: 7px 11px; selection-background-color: @accent; }
QComboBox { border: 1px solid #383838; border-radius: 9px; background: #0b0b0b; padding: 6px 12px; }
QComboBox QAbstractItemView { background: #131313; selection-background-color: #30251a; }
QScrollArea { border: 0; background: transparent; }
QWidget#lightingControls, QWidget#lightingViewport,
QWidget#sidebarContent, QWidget#sidebarViewport { background: #0c0c0c; }
QWidget#presetsViewport, QWidget#presetStrip, QWidget#settingsViewport { background: #000; }
QScrollBar:horizontal { height: 8px; background: #111; margin: 0; }
QScrollBar::handle:horizontal { background: #3d3d3d; border-radius: 4px; min-width: 20px; }
QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal { width: 0; }
QScrollBar:vertical { width: 9px; background: #111; margin: 0; }
QScrollBar::handle:vertical { background: #3d3d3d; border-radius: 4px; min-height: 23px; }
QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0; }
QSlider::groove:horizontal { background: #262626; height: 11px; border-radius: 4px; }
QSlider::sub-page:horizontal { background: @accent; border-radius: 4px; }
QSlider::handle:horizontal { background: #eeeeee; border: 1px solid #a0a0a0; border-radius: 9px; width: 17px; margin: -4px 0; }
QSlider:focus::handle:horizontal { border-color: @accent; }
QProgressBar { min-height: 15px; text-align: center; border-radius: 6px; background: #252525; }
QProgressBar::chunk { background: @accent; border-radius: 5px; }
QMenu, QListWidget { background: #131313; border: 1px solid #333333; }
QMenu::item { padding: 7px 20px; }
QMenu::item:selected, QListWidget::item:selected { background: #30251a; }
"""
if WINDOWS:
    THEME = THEME.replace("'Noto Sans'", "'Segoe UI'")


def backend_path():
    if os.environ.get("SC3_RGB_BACKEND"):
        return os.environ["SC3_RGB_BACKEND"]
    directories = [PROJECT, PROJECT / "target/release", PROJECT / "target/debug"]
    if getattr(sys, "frozen", False):
        directories.insert(0, Path(sys.executable).resolve().parent)
    for directory in directories:
        path = directory / BACKEND_NAME
        if path.is_file() and os.access(path, os.X_OK):
            return str(path)
    return shutil.which(BACKEND_NAME)


def config_home():
    if WINDOWS:
        return Path(os.environ.get("APPDATA", Path.home() / "AppData/Roaming"))
    return Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))


def windows_shortcuts():
    roots = [config_home() / "Microsoft/Windows/Start Menu/Programs",
             Path(os.environ.get("PROGRAMDATA", "C:/ProgramData")) / "Microsoft/Windows/Start Menu/Programs",
             Path(QStandardPaths.writableLocation(QStandardPaths.StandardLocation.DesktopLocation))]
    seen = set()
    for root in roots:
        for path in root.rglob("*"):
            if path.suffix.lower() == ".lnk" and path.is_file() and str(path).casefold() not in seen:
                seen.add(str(path).casefold())
                yield path


class Bridge(QObject):
    event = Signal(dict)

    def __init__(self, executable, demo):
        super().__init__()
        self.process = QProcess(self)
        self.demo = demo
        self.executable = executable
        self.pending = bytearray()
        self.stderr = ""
        self.closing = False
        self.process.readyReadStandardOutput.connect(self.read)
        self.process.readyReadStandardError.connect(self.read_errors)
        self.process.finished.connect(self.finished)
        self.process.errorOccurred.connect(self.failed)

    def start(self):
        self.process.start(self.executable, ["serve", *(["--demo"] if self.demo else [])])

    def send(self, op, **fields):
        if self.process.state() != QProcess.ProcessState.NotRunning:
            self.process.write((json.dumps({"op": op, **fields}, ensure_ascii=False) + "\n").encode())

    def read(self):
        self.pending.extend(bytes(self.process.readAllStandardOutput()))
        while (end := self.pending.find(b"\n")) >= 0:
            line = self.pending[:end]
            del self.pending[:end + 1]
            try:
                event = json.loads(line)
            except ValueError as exc:
                self.event.emit({"type": "error", "detail": f"Invalid response from Rust backend: {exc}"})
                continue
            if isinstance(event, dict):
                self.event.emit(event)

    def read_errors(self):
        incoming = bytes(self.process.readAllStandardError()).decode(errors="replace")
        self.stderr = (self.stderr + incoming)[-4096:]

    def finished(self, *_):
        if not self.closing:
            self.event.emit({"type": "backend_error", "detail": self.stderr.strip() or "Rust backend stopped"})

    def failed(self, _):
        if not self.closing and self.process.error() == QProcess.ProcessError.FailedToStart:
            self.event.emit({"type": "backend_error", "detail": self.process.errorString()})

    def stop(self):
        self.closing = True
        if self.process.state() == QProcess.ProcessState.NotRunning:
            return
        self.send("quit")
        self.process.closeWriteChannel()
        self.process.waitForFinished(1500)


def desk_name(path):
    if path.suffix == ".desktop":
        config = configparser.ConfigParser(interpolation=None, strict=False)
        try:
            config.read(path, encoding="utf-8")
            return config.get("Desktop Entry", "Name", fallback=path.stem)
        except (configparser.Error, UnicodeError, OSError):
            pass
    return path.stem or path.name


def choose_action(parent, pad):
    dialog = QDialog(parent)
    dialog.setWindowTitle(tr("Choose application for Custom {button}", button=pad))
    dialog.resize(550, 440)
    layout = QVBoxLayout(dialog)
    layout.setContentsMargins(21, 20, 21, 21)
    heading = label("", "heading")
    localize(heading, "text", "Choose what Custom {button} launches", button=pad)
    layout.addWidget(heading)
    search = QLineEdit()
    search.setPlaceholderText(tr("Search installed apps…"))
    layout.addWidget(search)
    apps = QListWidget()
    layout.addWidget(apps, 1)
    local = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share"))
    data_dirs = os.environ.get("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":")
    paths = (base / "applications" for base in [local, *(Path(x) for x in data_dirs if x),
             Path("/var/lib/flatpak/exports/share"), Path.home() / ".local/share/flatpak/exports/share"])
    seen = set()
    for root in (() if WINDOWS else paths):
        for path in root.glob("*.desktop"):
            if path.name in seen or not path.is_file():
                continue
            parser = configparser.ConfigParser(interpolation=None, strict=False)
            try:
                parser.read(path, encoding="utf-8")
                entry = parser["Desktop Entry"]
                if entry.get("Type") != "Application" or entry.get("NoDisplay", "false").lower() == "true" or entry.get("Hidden", "false").lower() == "true":
                    continue
            except (configparser.Error, KeyError, OSError, UnicodeError):
                continue
            item = QListWidgetItem(QIcon.fromTheme(entry.get("Icon", "")), entry.get("Name", path.stem))
            item.setData(Qt.ItemDataRole.UserRole, str(path.absolute()))
            item.setToolTip(str(path))
            apps.addItem(item)
            seen.add(path.name)
    if WINDOWS:
        for path in windows_shortcuts():
            item = QListWidgetItem(path.stem)
            item.setData(Qt.ItemDataRole.UserRole, str(path.absolute()))
            item.setToolTip(str(path))
            apps.addItem(item)
    apps.sortItems()
    chosen = []

    def pick(item=None):
        item = item or apps.currentItem()
        if item is not None:
            chosen.append({"path": item.data(Qt.ItemDataRole.UserRole), "name": item.text()})
            dialog.accept()

    def browse():
        file, _ = QFileDialog.getOpenFileName(dialog, tr("Choose Windows app or shortcut" if WINDOWS else "Choose Linux app or executable"), str(Path.home()),
                                            tr("Applications and shortcuts (*.exe *.lnk)" if WINDOWS else "All files (*);;Desktop entries (*.desktop)"),
                                            options=QFileDialog.Option.DontUseNativeDialog)
        if file:
            path = Path(file)
            chosen.append({"path": str(path), "name": desk_name(path)})
            dialog.accept()

    def match(query):
        for index in range(apps.count()):
            item = apps.item(index)
            item.setHidden(query.casefold() not in item.text().casefold())

    search.textChanged.connect(match)
    apps.itemDoubleClicked.connect(pick)
    row = QHBoxLayout()
    row.addWidget(button("Browse…", action=browse))
    row.addStretch(1)
    row.addWidget(button("Cancel", action=dialog.reject))
    row.addWidget(button("Choose App", name="primary", action=lambda: pick()))
    layout.addLayout(row)
    search.setFocus()
    return chosen[0] if dialog.exec() and chosen else None


class Window(QMainWindow):
    def __init__(self, bridge, icon, demo, launcher=None):
        super().__init__()
        self.bridge, self.icon, self.demo = bridge, icon, demo
        self.launcher = launcher
        self.settings = {}
        self.hardware = {}
        self.draft = deepcopy(DEFAULT_LIGHT)
        self.selected = None
        self.adding = False
        self.take_light = False
        self.autocheck_done = False
        self.firmware_dialog = None
        self.firmware_busy = False
        self.zone_dialog = None
        self.exiting = False
        self.latest_action_attempt = 0
        self.accent_hex = ""
        self.animation_preview = None
        self.setWindowTitle(NAME)
        self.setWindowIcon(icon)
        self.setWindowFlag(Qt.WindowType.FramelessWindowHint)
        self.resize(1350, 780)
        self.setMinimumSize(1060, 660)

        root = QWidget()
        root.setObjectName("root")
        self.setCentralWidget(root)
        frame = QVBoxLayout(root)
        frame.setContentsMargins(0, 0, 0, 0)
        frame.setSpacing(0)
        frame.addWidget(self.titlebar())
        frame.addWidget(rule())
        main = QVBoxLayout()
        main.setContentsMargins(26, 22, 26, 20)
        main.setSpacing(20)
        frame.addLayout(main, 1)
        workspace = QHBoxLayout()
        workspace.setSpacing(24)
        workspace.addWidget(self.sidebar())
        self.stack = QStackedWidget()
        self.stack.addWidget(self.lighting_page())
        self.stack.addWidget(self.settings_page())
        workspace.addWidget(self.stack, 1)
        main.addLayout(workspace, 1)
        main.addWidget(self.footer())
        self.grip = QSizeGrip(root)
        self.grip.setFixedSize(15, 15)
        root.installEventFilter(self)

        self.preview_timer = QTimer(self)
        self.preview_timer.setSingleShot(True)
        self.preview_timer.setInterval(35)
        self.preview_timer.timeout.connect(lambda: self.bridge.send("preview", lighting=self.draft))
        self.tray = self.create_tray()
        bridge.event.connect(self.receive)
        self.sync_lighting()
        self.sync_status()

    def titlebar(self):
        shell = QWidget()
        shell.setFixedHeight(66)
        layout = QHBoxLayout(shell)
        layout.setContentsMargins(27, 0, 11, 0)
        logo = label()
        logo.setPixmap(self.icon.pixmap(25, 25))
        left = QHBoxLayout()
        left.addWidget(logo)
        left.addSpacing(5)
        left.addWidget(label(NAME, "section"))
        left.addStretch(1)
        layout.addLayout(left, 1)
        heading = label(NAME, "heading")
        if self.demo:
            localize(heading, "text", "{name} · Demo", name=NAME)
        layout.addWidget(heading)
        right = QHBoxLayout()
        right.addStretch(1)
        for text, description, callback in (("—", "Minimize", self.showMinimized),
                                             ("□", "Maximize or restore", self.maximize), ("×", "Close", self.close)):
            control = button(text, name="titlebar", action=callback)
            control.setFixedSize(42, 35)
            localize(control, "accessibleName", description)
            right.addWidget(control)
        layout.addLayout(right, 1)
        shell.installEventFilter(self)
        self.title_surface = shell
        return shell

    def eventFilter(self, watched, event):
        if watched is self.centralWidget() and event.type() == QEvent.Type.Resize and hasattr(self, "grip"):
            self.grip.move(event.size().width() - 16, event.size().height() - 16)
            self.grip.raise_()
        if watched is getattr(self, "title_surface", None):
            if event.type() == QEvent.Type.MouseButtonDblClick and event.button() == Qt.MouseButton.LeftButton:
                self.maximize()
                return True
            if event.type() == QEvent.Type.MouseButtonPress and event.button() == Qt.MouseButton.LeftButton:
                if self.windowHandle() and self.windowHandle().startSystemMove():
                    return True
        return super().eventFilter(watched, event)

    def maximize(self):
        self.showNormal() if self.isMaximized() else self.showMaximized()

    def sidebar(self):
        def side_label(text="", style=None, *, centered=False):
            item = label(text, style, wrap=True)
            # The viewport sets the width; text may need more height after translation.
            policy = item.sizePolicy()
            policy.setHorizontalPolicy(QSizePolicy.Policy.Ignored)
            item.setSizePolicy(policy)
            if centered:
                item.setAlignment(Qt.AlignmentFlag.AlignHCenter)
            return item

        panel = card()
        panel.setFixedWidth(250)
        panel_layout = QVBoxLayout(panel)
        panel_layout.setContentsMargins(8, 8, 8, 8)
        self.sidebar_scroll = sidebar_scroll = QScrollArea()
        sidebar_scroll.viewport().setObjectName("sidebarViewport")
        sidebar_scroll.setWidgetResizable(True)
        sidebar_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        content = QWidget()
        content.setObjectName("sidebarContent")
        box = QVBoxLayout(content)
        box.setContentsMargins(8, 9, 8, 10)
        box.setSpacing(7)
        self.mixer = MixerPreview()
        self.mixer.zoneClicked.connect(self.select_zone_on_mixer)
        preview = QVBoxLayout()
        preview.setSpacing(2)
        preview.addWidget(self.mixer)
        self.mixer_hint = side_label("Click a button to edit its light", "muted", centered=True)
        preview.addWidget(self.mixer_hint)
        box.addLayout(preview)
        box.addWidget(side_label("FIFINE SC3", "heading", centered=True))
        self.connection_text = side_label("●  Checking…", centered=True)
        box.addWidget(self.connection_text)
        box.addWidget(rule())
        box.addWidget(side_label("◉  Device Status", "section"))
        self.health = side_label("Checking the device", "muted")
        self.health.setTextFormat(Qt.TextFormat.PlainText)
        box.addWidget(self.health)
        box.addWidget(rule())
        self.light_switch = button("⏻   Lighting", name="sidebar", action=self.toggle_light, height=36)
        box.addWidget(self.light_switch)
        self.light_detail = side_label("RGB lighting is on.", "muted")
        box.addWidget(self.light_detail)
        box.addWidget(button("⚙   Settings", name="sidebar", action=self.open_settings, height=39))
        auto = QHBoxLayout()
        description = QVBoxLayout()
        description.setSpacing(3)
        description.addWidget(side_label("Start with Windows" if WINDOWS else "Start with Linux"))
        description.addWidget(side_label("Restore RGB state at login", "muted"))
        auto.addLayout(description, 1)
        self.autostart = Toggle("Start with Windows" if WINDOWS else "Start with Linux")
        self.autostart.toggled.connect(self.set_autostart)
        auto.addWidget(self.autostart)
        box.addLayout(auto)
        box.addStretch(1)
        side_footer = QVBoxLayout()
        side_footer.setSpacing(2)
        self.fw_version = side_label("FW: —", "muted")
        side_footer.addWidget(self.fw_version)
        app_version = side_label("", "muted")
        localize(app_version, "text", "App: {version}", version=__version__)
        side_footer.addWidget(app_version)
        box.addLayout(side_footer)
        sidebar_scroll.setWidget(content)
        panel_layout.addWidget(sidebar_scroll)
        return panel

    def lighting_page(self):
        panel = QWidget()
        layout = QVBoxLayout(panel)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(14)
        upper = card()
        columns = QHBoxLayout(upper)
        columns.setContentsMargins(16, 17, 20, 17)
        columns.setSpacing(22)
        self.wheel = ColorWheel()
        self.wheel.changed.connect(self.set_color)
        columns.addWidget(self.wheel, 42)
        columns.addWidget(rule(True))
        controls_panel = QWidget()
        controls_panel.setObjectName("lightingControls")
        self.lighting_controls = controls = QVBoxLayout(controls_panel)
        controls.setContentsMargins(0, 0, 2, 0)
        controls.setSpacing(7)
        self.zone_panel = QWidget()
        zone_controls = QVBoxLayout(self.zone_panel)
        zone_controls.setContentsMargins(0, 0, 0, 0)
        zone_row = QHBoxLayout()
        zone_row.addWidget(label("RGB zone", "section"))
        self.zone_select = QComboBox()
        self.zone_select.setSizeAdjustPolicy(QComboBox.SizeAdjustPolicy.AdjustToMinimumContentsLengthWithIcon)
        self.zone_select.setMinimumContentsLength(8)
        localize(self.zone_select, "accessibleName", "RGB zone")
        self.zone_select.addItems([tr(name) for name in ZONE_NAMES])
        self.zone_select.setCurrentIndex(PRIMARY_ZONE)
        self.zone_select.currentIndexChanged.connect(lambda _index: self.sync_lighting())
        zone_row.addWidget(self.zone_select, 1)
        zone_controls.addLayout(zone_row)
        self.zone_hint = label("", "secondary", wrap=True)
        self.zone_hint.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        zone_controls.addWidget(self.zone_hint)
        controls.addWidget(self.zone_panel)

        self.color_fields = QWidget()
        fields = QVBoxLayout(self.color_fields)
        fields.setContentsMargins(0, 0, 0, 0)
        fields.setSpacing(7)
        self.hex_field = QLineEdit()
        localize(self.hex_field, "accessibleName", "HEX color")
        self.hex_field.setValidator(QRegularExpressionValidator(QRegularExpression("#?[0-9a-fA-F]{0,6}"), self.hex_field))
        self.hex_field.setFixedHeight(42)
        self.hex_field.textEdited.connect(self.hex_edit)
        self.hex_field.editingFinished.connect(self.sync_lighting)
        fields.addWidget(label("HEX", "section"))
        hex_row = QHBoxLayout()
        hex_row.setSpacing(17)
        hex_row.addWidget(self.hex_field, 1)
        self.swatch = card()
        self.swatch.setFixedSize(114, 45)
        hex_row.addWidget(self.swatch)
        fields.addLayout(hex_row)
        rgb = QHBoxLayout()
        self.rgb = []
        for index, name in enumerate("RGB"):
            vertical = QVBoxLayout()
            vertical.setSpacing(5)
            vertical.addWidget(label(name, "section"))
            edit = QLineEdit()
            edit.setMaxLength(3)
            edit.setValidator(QRegularExpressionValidator(QRegularExpression("[0-9]{0,3}"), edit))
            edit.setFixedHeight(38)
            localize(edit, "accessibleName", "{channel} channel", channel=name)
            edit.textEdited.connect(lambda text, index=index: self.rgb_edit(index, text))
            edit.editingFinished.connect(self.sync_lighting)
            self.rgb.append(edit)
            vertical.addWidget(edit)
            rgb.addLayout(vertical, 1)
        fields.addLayout(rgb)
        controls.addWidget(self.color_fields)
        self.brightness_panel = QWidget()
        brightness = QVBoxLayout(self.brightness_panel)
        brightness.setContentsMargins(0, 0, 0, 0)
        brightness.setSpacing(7)
        self.brightness, self.brightness_text, self.brightness_title = self.add_slider(
            brightness, "Brightness", 0, "☼", "☀", self.brightness_changed
        )
        controls.addWidget(self.brightness_panel)
        controls.addWidget(rule())
        effects_heading = QHBoxLayout()
        effects_heading.addWidget(label("Effects", "section"))
        effects_heading.addStretch(1)
        self.more_effects = QToolButton()
        self.more_effects.setObjectName("moreEffects")
        self.more_effects.setPopupMode(QToolButton.ToolButtonPopupMode.InstantPopup)
        self.more_effects.setCursor(Qt.CursorShape.PointingHandCursor)
        localize(self.more_effects, "accessibleName", "More lighting effects")
        effects_menu = QMenu(self.more_effects)
        self.more_actions = {}
        for code, name in MORE_EFFECTS:
            if code == ZONE_EFFECT:
                effects_menu.addSeparator()
            action = menu_action(effects_menu, name)
            action.setCheckable(True)
            action.triggered.connect(lambda _checked, code=code: self.effect_changed(code))
            self.more_actions[code] = action
        self.more_effects.setMenu(effects_menu)
        effects_heading.addWidget(self.more_effects)
        controls.addLayout(effects_heading)
        effects = QGridLayout() if WINDOWS else QHBoxLayout()
        self.effect_buttons = {}
        self.effect_group = QButtonGroup(panel)
        for index, (code, name) in enumerate(EFFECTS):
            control = button(name, name="effect", height=34)
            control.setCheckable(True)
            control.clicked.connect(lambda checked, code=code: self.effect_changed(code))
            self.effect_group.addButton(control)
            self.effect_buttons[code] = control
            if WINDOWS:
                effects.addWidget(control, index // 3, index % 3)
            else:
                effects.addWidget(control, 1)
        controls.addLayout(effects)
        self.speed_panel = QWidget()
        speed = QVBoxLayout(self.speed_panel)
        speed.setContentsMargins(0, 5, 0, 0)
        self.speed, self.speed_text, _ = self.add_slider(speed, "Speed", 1, "Slow", "Fast", self.speed_changed)
        controls.addWidget(self.speed_panel)
        self.animation_hint = label("", "secondary", wrap=True)
        controls.addWidget(self.animation_hint)

        self.two_tone_panel = QWidget()
        secondary = QHBoxLayout(self.two_tone_panel)
        secondary.setContentsMargins(0, 0, 0, 0)
        secondary.addWidget(label("Second color", "section"))
        secondary.addStretch(1)
        self.secondary_button = button("", height=31, action=lambda: self.choose_effect_color())
        localize(self.secondary_button, "accessibleName", "Choose second color")
        secondary.addWidget(self.secondary_button)
        controls.addWidget(self.two_tone_panel)

        self.button_flash_panel = QWidget()
        flash = QVBoxLayout(self.button_flash_panel)
        flash.setContentsMargins(0, 0, 0, 0)
        flash.setSpacing(6)
        self.button_flash_hint = label("", "secondary", wrap=True)
        flash.addWidget(self.button_flash_hint)
        flash_row = QHBoxLayout()
        self.flash_color_buttons = []
        for index, pad in enumerate("ABCD"):
            swatch = button("", height=31, action=lambda index=index: self.choose_effect_color(index))
            localize(swatch, "accessibleName", "Choose flash color for Custom {button}", button=pad)
            self.flash_color_buttons.append(swatch)
            flash_row.addWidget(swatch, 1)
        flash.addLayout(flash_row)
        controls.addWidget(self.button_flash_panel)

        controls.addStretch(1)
        self.lighting_scroll = QScrollArea()
        self.lighting_scroll.viewport().setObjectName("lightingViewport")
        self.lighting_scroll.setWidgetResizable(True)
        self.lighting_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.lighting_scroll.setWidget(controls_panel)
        columns.addWidget(self.lighting_scroll, 58)
        layout.addWidget(upper, 1)

        presets_header = QHBoxLayout()
        presets_header.addSpacing(14)
        presets_header.addWidget(label("Presets", "section"))
        presets_header.addStretch(1)
        self.preset_hint = label("Changes save with Apply", "muted")
        presets_header.addWidget(self.preset_hint)
        layout.addLayout(presets_header)
        self.preset_scroll = QScrollArea()
        self.preset_scroll.viewport().setObjectName("presetsViewport")
        self.preset_scroll.setWidgetResizable(True)
        self.preset_scroll.setFixedHeight(78)
        self.preset_scroll.setVerticalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        layout.addWidget(self.preset_scroll)
        row = QHBoxLayout()
        row.setSpacing(16)
        self.apply_button = button("✓   Apply", name="apply", height=78, action=self.apply_light)
        row.addWidget(self.apply_button, 1)
        row.addWidget(button("■   Stop", name="stop", height=78, action=self.stop_light), 1)
        layout.addLayout(row)
        return panel

    def add_slider(self, layout, title, minimum, start, end, callback):
        heading = QHBoxLayout()
        title_label = label(title, "section")
        heading.addWidget(title_label)
        heading.addStretch(1)
        value = label("", "accent")
        heading.addWidget(value)
        layout.addLayout(heading)
        row = QHBoxLayout()
        row.addWidget(label(start, "secondary"))
        slider = QSlider(Qt.Orientation.Horizontal)
        slider.setRange(minimum, 100)
        localize(slider, "accessibleName", title)
        slider.valueChanged.connect(callback)
        row.addWidget(slider, 1)
        row.addWidget(label(end, "secondary"))
        layout.addLayout(row)
        return slider, value, title_label

    def settings_page(self):
        panel = QWidget()
        layout = QVBoxLayout(panel)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(17)
        top = QHBoxLayout()
        top.addWidget(label("Settings", "heading"))
        top.addStretch(1)
        top.addWidget(label("Language"))
        self.language_select = QComboBox()
        localize(self.language_select, "accessibleName", "Language")
        self.language_select.addItem("English", "en")
        self.language_select.addItem("Русский", "ru")
        self.language_select.currentIndexChanged.connect(
            lambda _index: self.bridge.send("set_language", language=self.language_select.currentData())
        )
        top.addWidget(self.language_select)
        top.addWidget(button("←  Back", action=lambda: self.stack.setCurrentIndex(0)))
        layout.addLayout(top)
        body = QHBoxLayout()
        body.setSpacing(22)
        nav = QVBoxLayout()
        group = QButtonGroup(panel)
        self.tabs = []
        for index, title in enumerate(("Custom Buttons", "Updates", "Troubleshooting", "Audio")):
            entry = button(title, height=46)
            entry.setFixedWidth(177)
            entry.setCheckable(True)
            entry.clicked.connect(lambda checked, index=index: self.select_settings(index))
            self.tabs.append(entry)
            group.addButton(entry)
            nav.addWidget(entry)
        nav.addStretch(1)
        body.addLayout(nav)
        self.settings_stack = QStackedWidget()
        for page in (self.custom_settings(), self.update_settings(), self.troubleshooting(), self.audio_settings()):
            scroll = QScrollArea()
            scroll.viewport().setObjectName("settingsViewport")
            scroll.setWidgetResizable(True)
            scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
            scroll.setWidget(page)
            self.settings_stack.addWidget(scroll)
        body.addWidget(self.settings_stack, 1)
        layout.addLayout(body, 1)
        return panel

    def page_card(self, title, description):
        panel = card()
        layout = QVBoxLayout(panel)
        layout.setContentsMargins(25, 23, 25, 23)
        layout.setSpacing(13)
        layout.addWidget(label(title, "heading"))
        layout.addWidget(label(description, "secondary", wrap=True))
        return panel, layout

    def custom_settings(self):
        panel, layout = self.page_card("Custom Buttons", "Use the physical SC3 Custom A–D buttons to launch applications.")
        shortcuts = card("subcard")
        row = QHBoxLayout(shortcuts)
        row.setContentsMargins(16, 13, 16, 13)
        summary = QVBoxLayout()
        summary.addWidget(label("Custom Button Shortcuts", "section"))
        self.shortcut_detail = label("Original SC3 button behavior is active.", "secondary", wrap=True)
        summary.addWidget(self.shortcut_detail)
        row.addLayout(summary, 1)
        self.shortcuts = Toggle("Enable Custom Button Shortcuts")
        self.shortcuts.toggled.connect(lambda value: self.bridge.send("set_shortcuts", enabled=value))
        row.addWidget(self.shortcuts)
        layout.addWidget(shortcuts)
        self.custom_update = button("Update Firmware", name="primary", action=lambda: self.begin_firmware("rgb"))
        layout.addWidget(self.custom_update, 0, Qt.AlignmentFlag.AlignRight)
        targets = card("subcard")
        grid = QVBoxLayout(targets)
        grid.setContentsMargins(16, 13, 16, 13)
        self.actions = {}
        self.app_tests = {}
        for pad in "ABCD":
            row = QHBoxLayout()
            key = label("", "section")
            localize(key, "text", "Custom {button}", button=pad)
            key.setFixedWidth(88)
            row.addWidget(key)
            value = label("Not assigned", "secondary", wrap=True)
            value.setTextFormat(Qt.TextFormat.PlainText)
            self.actions[pad] = value
            row.addWidget(value, 1)
            row.addWidget(button("Choose App", name="compact", height=34, action=lambda pad=pad: self.assign(pad)))
            run_test = button("Test App", name="compact", height=34, action=lambda pad=pad: self.bridge.send("test_action", button=pad))
            localize(run_test, "toolTip", "Launch the app assigned to {button} without pressing the device", button=pad)
            run_test.setEnabled(False)
            self.app_tests[pad] = run_test
            row.addWidget(run_test)
            row.addWidget(button("Clear", name="compact", height=34, action=lambda pad=pad: self.bridge.send("set_action", button=pad, action=None)))
            if self.demo:
                row.addWidget(button("Test", name="compact", height=34, action=lambda pad=pad: self.bridge.send("demo_button", button=pad)))
            grid.addLayout(row)
        layout.addWidget(targets)
        self.usb_event_detail = label("No CUSTOM USB events received yet.", "secondary", wrap=True)
        self.launch_detail = label("Test App checks the app launch independently of USB input.", "muted", wrap=True)
        for status in (self.usb_event_detail, self.launch_detail):
            status.setTextFormat(Qt.TextFormat.PlainText)
            status.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
            layout.addWidget(status)
        self.check_button_input = button("Check Button Input", name="compact", height=34,
                                         action=lambda: self.bridge.send("check_button_input"))
        localize(self.check_button_input, "toolTip",
                 "Read the mixer release counter once. This does not launch an app.")
        layout.addWidget(self.check_button_input, 0, Qt.AlignmentFlag.AlignLeft)
        self.button_diagnostic = label("", "secondary", wrap=True)
        self.button_diagnostic.setTextFormat(Qt.TextFormat.PlainText)
        self.button_diagnostic.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
        layout.addWidget(self.button_diagnostic)
        layout.addStretch(1)
        return panel

    def update_settings(self):
        panel, layout = self.page_card("Updates", "Keep the application and your SC3 firmware up to date.")
        layout.addWidget(label("APPLICATION", "muted"))
        app = card("subcard")
        area = QVBoxLayout(app)
        area.setContentsMargins(16, 12, 16, 12)
        line = QHBoxLayout()
        app_version = label("", "section")
        localize(app_version, "text", "Current: {version} · Windows" if WINDOWS else "Current: {version} · Linux", version=__version__)
        line.addWidget(app_version, 1)
        self.update_detail = label("Not checked", "secondary", wrap=True)
        self.update_detail.setTextFormat(Qt.TextFormat.PlainText)
        line.addWidget(self.update_detail, 1)
        area.addLayout(line)
        actions = QHBoxLayout()
        self.check_updates = Toggle("Automatically check for updates")
        self.check_updates.toggled.connect(lambda enabled: self.bridge.send("set_update_check", enabled=enabled))
        actions.addWidget(self.check_updates)
        actions.addWidget(label("Automatically check for updates", "secondary", wrap=True), 1)
        actions.addWidget(button("Check for Updates", action=self.start_update_check))
        actions.addWidget(button("GitHub ↗", action=lambda: QDesktopServices.openUrl(QUrl(PROJECT_URL))))
        area.addLayout(actions)
        layout.addWidget(app)
        layout.addWidget(label("MIXER FIRMWARE", "muted"))
        mixer = card("subcard")
        area = QVBoxLayout(mixer)
        area.setContentsMargins(16, 12, 16, 12)
        self.current_fw = label("Current: Not detected", "section")
        area.addWidget(self.current_fw)
        area.addWidget(label("Recommended: RGB Zones LIN2 with CUSTOM A–D and Line In", "secondary", wrap=True))
        row = QHBoxLayout()
        self.fw_help = label("Connect a supported FIFINE SC3.", "muted", wrap=True)
        row.addWidget(self.fw_help, 1)
        self.fw_file = button("Choose Firmware File…", action=lambda: self.choose_firmware(self.main_firmware_target()))
        self.fw_update = button("Update Firmware", name="primary", action=lambda: self.begin_firmware(self.main_firmware_target()))
        row.addWidget(self.fw_file)
        row.addWidget(self.fw_update)
        area.addLayout(row)
        actions = QHBoxLayout()
        actions.addStretch(1)
        self.fw_rollback = button("Restore RGB+ 1.5", action=lambda: self.begin_firmware("rgb"))
        actions.addWidget(self.fw_rollback)
        self.zone_test_button = button("Identify RGB Zones…", action=self.open_zone_test)
        actions.addWidget(self.zone_test_button)
        area.addLayout(actions)
        layout.addWidget(mixer)
        layout.addStretch(1)
        return panel

    def audio_settings(self):
        panel, layout = self.page_card("Audio", "Choose where the signal from the SC3 Line In jack goes.")
        controls = card("subcard")
        area = QVBoxLayout(controls)
        area.setContentsMargins(16, 12, 16, 12)
        area.addWidget(label("Line In routing", "section"))
        row = QHBoxLayout()
        self.line_in_select = QComboBox()
        localize(self.line_in_select, "accessibleName", "Line In routing")
        for route, title in LINE_IN_ROUTES:
            self.line_in_select.addItem(tr(title), route)
        self.line_in_select.setEnabled(False)
        self.line_in_select.activated.connect(
            lambda index: self.bridge.send("set_line_in_route", route=self.line_in_select.itemData(index))
        )
        row.addWidget(self.line_in_select)
        row.addStretch(1)
        self.line_in_updates = button("Firmware Updates…", action=lambda: self.select_settings(1))
        self.line_in_updates.hide()
        row.addWidget(self.line_in_updates)
        area.addLayout(row)
        self.line_in_status = label("Connect your FIFINE SC3 over USB", "secondary", wrap=True)
        self.line_in_status.setTextFormat(Qt.TextFormat.PlainText)
        area.addWidget(self.line_in_status)
        area.addWidget(label("This setting controls only Line In. It does not mute your microphone.", "muted", wrap=True))
        layout.addWidget(controls)
        layout.addStretch(1)
        return panel

    def troubleshooting(self):
        panel, layout = self.page_card("Troubleshooting", "Repair, recovery and Windows HID access for your FIFINE SC3." if WINDOWS else "Repair, recovery and Linux USB access for your FIFINE SC3.")
        restore = card("subcard")
        area = QVBoxLayout(restore)
        area.setContentsMargins(16, 12, 16, 12)
        area.addWidget(label("Restore Original Firmware", "section"))
        area.addWidget(label("Restore Stock V22 and remove RGB+ support. Works in normal mode or recovery mode on the same USB port.", "secondary", wrap=True))
        row = QHBoxLayout()
        row.addStretch(1)
        self.restore_file = button("Choose Stock File…", action=lambda: self.choose_firmware("stock"))
        self.restore_button = button("Restore Original Firmware", name="primary", action=lambda: self.begin_firmware("stock"))
        row.addWidget(self.restore_file)
        row.addWidget(self.restore_button)
        area.addLayout(row)
        layout.addWidget(restore)
        access = card("subcard")
        box = QVBoxLayout(access)
        box.setContentsMargins(16, 12, 16, 12)
        box.addWidget(label("USB access", "section"))
        box.addWidget(label("SC3 uses the built-in Windows HID driver. Close other mixer software before connecting." if WINDOWS else "After installing the udev rule, unplug and reconnect the mixer.", "secondary", wrap=True))
        commands = QHBoxLayout()
        if not WINDOWS:
            commands.addWidget(button("Copy USB Setup Commands", action=self.copy_udev))
        commands.addWidget(button("Reconnect", action=self.reconnect))
        commands.addWidget(button("Firmware Logs", action=self.open_logs))
        commands.addStretch(1)
        box.addLayout(commands)
        layout.addWidget(access)
        repair = card("subcard")
        repair_layout = QVBoxLayout(repair)
        repair_layout.setContentsMargins(16, 12, 16, 12)
        repair_layout.addWidget(label("RGB Zones LIN2", "section"))
        repair_layout.addWidget(label("LIN2 is the recommended firmware for repeated CUSTOM A–D events in Windows and includes RGB Zones with Line In routing.", "secondary", wrap=True))
        self.lin2_file = button("Choose LIN2 File…", action=lambda: self.choose_firmware("rgb_zones_cbtn_smooth"))
        self.lin2_file.setEnabled(False)
        repair_layout.addWidget(self.lin2_file)
        self.lin1_rollback = button("Restore RGB Zones (LIN1)", action=lambda: self.begin_firmware("rgb_zones"))
        self.lin1_rollback.hide()
        repair_layout.addWidget(self.lin1_rollback)
        layout.addWidget(repair)
        layout.addStretch(1)
        return panel

    def footer(self):
        panel = card("footer")
        panel.setFixedHeight(46)
        row = QHBoxLayout(panel)
        row.setContentsMargins(18, 1, 14, 1)
        self.usb_text = label("∿  Checking FIFINE SC3")
        row.addWidget(self.usb_text)
        row.addWidget(label("│ USB  ·", "muted"))
        self.hid_text = label("Checking HID", "secondary")
        row.addWidget(self.hid_text)
        self.transfer = label("", "muted")
        self.transfer.setTextFormat(Qt.TextFormat.PlainText)
        self.transfer.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        row.addWidget(self.transfer, 1)
        self.enable_rgb = button("Enable RGB Control", name="primary", height=32,
                                 action=lambda: self.begin_firmware(self.main_firmware_target()))
        row.addWidget(self.enable_rgb)
        row.addWidget(label("Having issues?", "muted"))
        row.addWidget(button("Reconnect  ›", name="reconnect", height=35, action=self.reconnect))
        return panel

    def create_tray(self):
        if self.demo:
            return None
        tray = QSystemTrayIcon(self.icon, self)
        tray.setToolTip(NAME)
        menu = QMenu(self)
        menu_action(menu, "Open", self.show_window)
        menu_action(menu, "Disable Custom Button Shortcuts", lambda: self.bridge.send("set_shortcuts", enabled=False))
        menu.addSeparator()
        menu_action(menu, "Exit", self.quit)
        tray.setContextMenu(menu)
        tray.activated.connect(lambda reason: self.show_window() if reason in (
            QSystemTrayIcon.ActivationReason.Trigger, QSystemTrayIcon.ActivationReason.DoubleClick) else None)
        tray.show()
        return tray

    def show_window(self):
        self.showNormal() if self.isMinimized() else self.show()
        self.raise_()
        self.activateWindow()

    def closeEvent(self, event):
        if self.firmware_busy:
            event.ignore()
        elif self.tray and QSystemTrayIcon.isSystemTrayAvailable() and not self.exiting:
            self.hide()
            event.ignore()
        else:
            event.accept()

    def quit(self):
        if not self.firmware_busy:
            self.exiting = True
            if self.tray:
                self.tray.hide()
            QApplication.quit()

    def set_accent(self, color):
        accent = color.name()
        if color.lightness() < 32:
            accent = color.lighter(180).name() if color.lightness() else "#515151"
        if accent == self.accent_hex:
            return
        self.accent_hex = accent
        adjusted = QColor(accent)
        contrast = "#141414" if (0.299 * adjusted.red() + 0.587 * adjusted.green() + 0.114 * adjusted.blue()) > 170 else "#ffffff"
        self.setStyleSheet(THEME.replace("@accent", accent).replace("@light", adjusted.lighter(118).name()).replace("@contrast", contrast))
        for switch in (self.autostart, self.shortcuts, self.check_updates):
            switch.setProperty("accent", accent)
            switch.update()

    def editing_zone(self):
        return self.zone_select.currentIndex() if self.draft["effect"] == ZONE_EFFECT else None

    def editable_color(self):
        zone = self.editing_zone()
        return self.draft["zone_colors"][zone] if zone is not None else self.draft["color"]

    def select_zone_on_mixer(self, index):
        self.stack.setCurrentIndex(0)
        with QSignalBlocker(self.zone_select):
            self.zone_select.setCurrentIndex(index)
        if self.draft["effect"] == ZONE_EFFECT:
            self.sync_lighting()
            self.lighting_scroll.verticalScrollBar().setValue(0)
        else:
            self.effect_changed(ZONE_EFFECT)

    def sync_lighting(self, update_hex=True, editing_rgb=None):
        rgb = self.editable_color()
        color = QColor(*rgb)
        self.set_accent(color)
        self.swatch.setStyleSheet(f"QFrame {{ background: {color.name()}; border: 2px solid {self.accent_hex}; border-radius: 9px; }}")
        self.wheel.set_color(color)
        if update_hex:
            self.hex_field.setText(color.name().upper())
        for index, (edit, value) in enumerate(zip(self.rgb, rgb)):
            if index != editing_rgb:
                edit.setText(str(value))
        zone = self.editing_zone()
        brightness = self.draft["zone_brightness"][zone] if zone is not None else self.draft["brightness"]
        with QSignalBlocker(self.brightness):
            self.brightness.setValue(brightness)
        self.brightness_text.setText(f"{brightness}%")
        localize(self.brightness_title, "text", "Zone Brightness" if zone is not None else "Brightness")
        if zone is not None:
            localize(self.brightness, "accessibleName", "Brightness for {zone}", zone=tr(ZONE_NAMES[zone]))
        else:
            localize(self.brightness, "accessibleName", "Brightness")
        effect = self.draft["effect"]
        # Make the zone slider reachable without scrolling on short windows.
        first, second = (self.brightness_panel, self.color_fields) if zone is not None else (self.color_fields, self.brightness_panel)
        index = self.lighting_controls.indexOf(second)
        if self.lighting_controls.indexOf(first) > index:
            self.lighting_controls.removeWidget(first)
            self.lighting_controls.insertWidget(index, first)
        self.zone_panel.setVisible(zone is not None)
        if zone is not None:
            self.sync_zone_swatches()
            self.sync_zone_hint()
            self.mixer.set_zone_lights(self.draft["zone_colors"], self.draft["zone_brightness"], self.draft["enabled"], zone)
        elif effect not in ANIMATION_HINTS:
            self.mixer.set_light(color, brightness, self.draft["enabled"])
        self.wheel.setEnabled(effect not in FIXED_ZONE_PALETTES)
        self.color_fields.setEnabled(effect not in FIXED_ZONE_PALETTES)
        self.sync_animation()
        if effect in self.effect_buttons:
            self.effect_buttons[effect].setChecked(True)
        elif active := self.effect_group.checkedButton():
            self.effect_group.setExclusive(False)
            active.setChecked(False)
            self.effect_group.setExclusive(True)
        for code, action in self.more_actions.items():
            action.setChecked(effect == code)
        active_name = self.more_actions[effect].text() if effect in self.more_actions else tr("More effects")
        self.more_effects.setText(f"{active_name}  ▾")

        speed_index = SPEED_INDEX.get(effect)
        self.speed_panel.setVisible(speed_index is not None)
        if speed_index is not None:
            value = self.draft["speeds"][speed_index]
            with QSignalBlocker(self.speed):
                self.speed.setValue(value)
            self.speed_text.setText(f"{value}%")
        self.two_tone_panel.setVisible(effect in TWO_TONE)
        if effect in TWO_TONE:
            self.paint_color_button(self.secondary_button, self.draft["secondary_color"])
        self.button_flash_panel.setVisible(effect == "button_flash")
        if effect == "button_flash":
            for pad, swatch, rgb in zip("ABCD", self.flash_color_buttons, self.draft["button_colors"]):
                self.paint_color_button(swatch, rgb, f"{pad}  ")
        self.sync_flash_hint()
        self.sync_light_detail()

    def sync_light_detail(self):
        text = ("Original FIFINE lighting." if self.hardware.get("lighting_stopped")
                else "RGB lighting is on." if self.draft["enabled"] else "Custom RGB lighting is off.")
        localize(self.light_detail, "text", text)

    def sync_flash_hint(self):
        text = tr("Flashes the whole mixer on release.")
        if not self.hardware.get("shortcuts_active"):
            text += " " + tr("Enable Custom Button Shortcuts.")
        self.button_flash_hint.setText(text)
        localize(self.button_flash_hint, "toolTip", "Settings → Custom Buttons → Enable Custom Button Shortcuts")

    def sync_zone_swatches(self):
        with QSignalBlocker(self.zone_select):
            for index, rgb in enumerate(self.draft["zone_colors"]):
                color = QColor(*rgb)
                if self.zone_select.itemData(index) != color.name():
                    swatch = QPixmap(16, 16)
                    swatch.fill(color)
                    self.zone_select.setItemIcon(index, QIcon(swatch))
                    self.zone_select.setItemData(index, color.name())

    def sync_zone_hint(self):
        if self.hardware.get("zone_count"):
            text = "Click a mixer button or select a zone here."
        elif self.hardware.get("rgb"):
            text = "This firmware uses the global color. RGB Zones firmware is needed for individual colors."
        else:
            text = "Connect an SC3 running RGB Zones firmware to preview individual colors."
        localize(self.zone_hint, "text", text)

    def animation_target(self):
        effect = self.draft["effect"]
        if (effect in ANIMATION_HINTS and self.draft["enabled"] and self.hardware.get("rgb")
                and not self.hardware.get("lighting_stopped") and self.hardware.get("zone_test") is None):
            return effect, bool(self.hardware.get("zone_count"))
        return None

    def sync_animation(self):
        hint = ANIMATION_HINTS.get(self.draft["effect"])
        self.animation_hint.setVisible(hint is not None)
        if hint is None:
            self.animation_preview = None
            return
        if not self.hardware.get("zone_count"):
            hint = ("RGB Zones is required for per-button animation. Showing a whole-mixer effect."
                    if self.hardware.get("rgb") else "Connect an SC3 running RGB Zones to run per-button animations.")
        localize(self.animation_hint, "text", hint)
        target = self.animation_target()
        if target is None or self.animation_preview != target:
            self.mixer.set_light(QColor(*self.draft["color"]), 0, False)
            self.animation_preview = None

    def show_animation_frame(self, event):
        zones = "colors" in event
        target = (event["effect"], zones)
        if self.animation_target() != target:
            return
        if zones:
            self.mixer.set_zone_frame(event["colors"])
        else:
            self.mixer.set_light(QColor(*event["color"]), 100, True)
        self.animation_preview = target

    @staticmethod
    def paint_color_button(swatch, rgb, prefix=""):
        color = QColor(*rgb)
        text_color = "#121212" if (299 * rgb[0] + 587 * rgb[1] + 114 * rgb[2]) >= 140000 else "#ffffff"
        swatch.setText(prefix + color.name().upper())
        swatch.setStyleSheet(
            f"QPushButton {{ background: {color.name()}; color: {text_color}; padding: 4px 8px; border-color: #565656; }} "
            "QPushButton:hover, QPushButton:focus { border-color: #cccccc; }"
        )

    def choose_effect_color(self, index=None):
        rgb = self.draft["secondary_color"] if index is None else self.draft["button_colors"][index]
        title = tr("Choose Second Color") if index is None else tr("Choose Flash Color for Custom {button}", button="ABCD"[index])
        color = QColorDialog.getColor(QColor(*rgb), self, title, QColorDialog.ColorDialogOption.DontUseNativeDialog)
        if color.isValid():
            new_rgb = [color.red(), color.green(), color.blue()]
            if index is None:
                self.draft["secondary_color"] = new_rgb
            else:
                self.draft["button_colors"][index] = new_rgb
            self.sync_lighting()
            self.preview_timer.start()

    def set_color(self, color, update_hex=True):
        self.editable_color()[:] = [color.red(), color.green(), color.blue()]
        self.sync_lighting(update_hex)
        self.preview_timer.start()

    def hex_edit(self, text):
        value = text.strip().lstrip("#")
        if len(value) == 6:
            color = QColor("#" + value)
            if color.isValid():
                self.set_color(color, update_hex=False)

    def rgb_edit(self, index, text):
        if text:
            self.editable_color()[index] = min(255, int(text))
            self.sync_lighting(editing_rgb=index)
            self.preview_timer.start()

    def brightness_changed(self, value):
        zone = self.editing_zone()
        if zone is None:
            self.draft["brightness"] = value
        else:
            self.draft["zone_brightness"][zone] = value
        self.sync_lighting()
        self.preview_timer.start()

    def speed_changed(self, value):
        index = SPEED_INDEX.get(self.draft["effect"])
        if index is not None:
            self.draft["speeds"][index] = value
            self.speed_text.setText(f"{value}%")
            self.preview_timer.start()

    def effect_changed(self, effect):
        self.draft["effect"] = effect
        self.sync_lighting()
        self.preview_timer.start()
        if effect == ZONE_EFFECT:
            self.lighting_scroll.verticalScrollBar().setValue(0)
        elif effect in ANIMATION_HINTS:
            QTimer.singleShot(0, lambda: self.lighting_scroll.ensureWidgetVisible(self.animation_hint, 0, 4))
        elif effect in TWO_TONE or effect == "button_flash":
            panel = self.button_flash_panel if effect == "button_flash" else self.two_tone_panel
            QTimer.singleShot(0, lambda: self.lighting_scroll.ensureWidgetVisible(panel, 0, 4))

    def toggle_light(self):
        self.draft["enabled"] = not self.draft["enabled"]
        self.sync_lighting()
        self.bridge.send("preview", lighting=self.draft)
        self.bridge.send("set_lighting", enabled=self.draft["enabled"])

    def stop_light(self):
        self.preview_timer.stop()
        self.bridge.send("default_lighting")

    @staticmethod
    def preset_name(preset):
        # Built-in presets have no saved lighting; user-supplied names are literal.
        name = preset["name"]
        return tr(name) if preset.get("lighting") is None else name

    def render_presets(self):
        content = QWidget()
        content.setObjectName("presetStrip")
        strip = QHBoxLayout(content)
        strip.setContentsMargins(0, 0, 0, 5)
        strip.setSpacing(10)
        self.preset_cards = []
        for index, preset in enumerate(self.settings.get("presets", [])):
            block = card("subcard")
            block.setFixedSize(132, 64)
            row = QHBoxLayout(block)
            row.setContentsMargins(3, 1, 4, 1)
            row.setSpacing(0)
            lighting = preset.get("lighting") or {}
            zoned = lighting.get("effect") == ZONE_EFFECT
            color = QColor(*(lighting["zone_colors"][PRIMARY_ZONE] if zoned else preset["color"]))
            item = button("", action=lambda index=index: self.select_preset(index))
            name = self.preset_name(preset)
            item.setAccessibleName(name)
            item.setToolTip(name)
            item.setStyleSheet("text-align: left; padding: 5px; background: transparent; border: 0")
            item_layout = QHBoxLayout(item)
            item_layout.setContentsMargins(5, 0, 0, 0)
            marker = label()
            marker.setFixedSize(20, 20)
            marker.setStyleSheet(f"background: {color.name()}; border-radius: 10px;")
            item_layout.addWidget(marker)
            captions = QVBoxLayout()
            captions.setSpacing(3)
            caption = label()
            caption.setTextFormat(Qt.TextFormat.PlainText)
            caption.setText(name)
            caption.setMinimumWidth(0)
            caption.setSizePolicy(QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
            captions.addWidget(caption)
            captions.addWidget(label(f"{len(ZONE_NAMES)} zones" if zoned else f"{preset['brightness']}%", "muted"))
            item_layout.addLayout(captions, 1)
            item.setFixedHeight(55)
            item.setContextMenuPolicy(Qt.ContextMenuPolicy.CustomContextMenu)
            item.customContextMenuRequested.connect(lambda pos, index=index, item=item: self.preset_menu(index, item.mapToGlobal(pos)))
            row.addWidget(item, 1)
            remove = QToolButton()
            remove.setText("×")
            remove.setAccessibleName(tr("Delete {name}", name=name))
            remove.setStyleSheet("padding: 0; background: transparent; border: 0;")
            remove.setFixedSize(15, 24)
            remove.clicked.connect(lambda checked, index=index: self.delete_preset(index))
            row.addWidget(remove, 0, Qt.AlignmentFlag.AlignTop)
            self.preset_cards.append((block, color.name()))
            strip.addWidget(block)
        add = button("＋  Add Preset", height=64, action=self.add_preset)
        add.setFixedWidth(132)
        strip.addWidget(add)
        strip.addStretch(1)
        self.preset_scroll.setWidget(content)
        self.highlight_presets()

    def highlight_presets(self):
        for index, (block, color) in enumerate(self.preset_cards):
            block.setStyleSheet(f"QFrame#subcard {{ border: 1px solid {color}; }}" if index == self.selected else "")

    def select_preset(self, index):
        self.adding = False
        self.selected = index
        preset = self.settings["presets"][index]
        if saved := preset.get("lighting"):
            self.draft = deepcopy(saved)
        elif self.draft["effect"] == ZONE_EFFECT or self.draft["effect"] in ANIMATION_HINTS:
            self.draft["effect"] = "static"
        self.draft.update(color=preset["color"].copy(), brightness=preset["brightness"], enabled=True)
        self.sync_lighting()
        self.highlight_presets()
        self.preview_timer.start()

    def add_preset(self):
        self.selected = None
        self.adding = True
        localize(self.preset_hint, "text", "New preset ready · choose Apply to save")
        self.highlight_presets()

    def delete_preset(self, index):
        if self.selected == index:
            self.selected = None
        elif self.selected is not None and self.selected > index:
            self.selected -= 1
        self.bridge.send("delete_preset", index=index)

    def preset_menu(self, index, position):
        menu = QMenu(self)
        menu_action(menu, "Rename", lambda: self.rename_preset(index))
        menu_action(menu, "Delete", lambda: self.delete_preset(index))
        menu.exec(position)

    def rename_preset(self, index):
        preset = self.settings["presets"][index]
        name, accepted = QInputDialog.getText(self, tr("Rename Preset"), tr("Name"), text=self.preset_name(preset))
        if accepted and name.strip():
            self.bridge.send("rename_preset", index=index, name=name.strip())

    def apply_light(self):
        name = None
        if self.adding:
            effect = self.draft["effect"]
            default = (self.more_actions[effect].text() if effect == ZONE_EFFECT or effect in ANIMATION_HINTS
                       else QColor(*self.draft["color"]).name().upper())
            name, accepted = QInputDialog.getText(self, tr("Add Preset"), tr("Preset name"), text=default)
            if not accepted:
                return
        self.preview_timer.stop()
        self.take_light = True
        self.bridge.send("save_light", lighting=self.draft, preset=self.selected, name=name, add=self.adding)

    def open_settings(self, index=0):
        self.stack.setCurrentIndex(1)
        self.select_settings(index)

    def select_settings(self, index):
        self.settings_stack.setCurrentIndex(index)
        self.tabs[index].setChecked(True)

    def assign(self, pad):
        action = choose_action(self, pad)
        if action:
            self.bridge.send("set_action", button=pad, action=action)

    def set_autostart(self, enabled):
        if self.launcher:
            self.bridge.send("set_autostart", enabled=enabled, launcher=self.launcher)
        else:
            self.bridge.send("set_autostart", enabled=enabled, python=str(Path(sys.executable).absolute()),
                             project=str(PROJECT) if (PROJECT / "Cargo.toml").is_file() else None)

    def start_update_check(self):
        localize(self.update_detail, "text", "Checking…")
        self.bridge.send("check_updates")

    def reconnect(self):
        self.message("Checking the device…")
        self.bridge.send("reconnect")

    def copy_udev(self):
        rule_name = "70-fifine-sc3-rgb.rules"
        path = PROJECT / "udev" / rule_name
        commands = ["sudo udevadm control --reload-rules"]
        if not any((directory / rule_name).is_file() for directory in
                   (Path("/etc/udev/rules.d"), Path("/usr/lib/udev/rules.d"))):
            if not path.is_file():
                self.message("Get the udev rule from the project sources.")
                return
            commands.insert(0, f"sudo install -m 644 {shlex.quote(str(path))} /etc/udev/rules.d/")
        QApplication.clipboard().setText("\n".join(commands))
        self.message("USB setup commands copied. Reconnect SC3 after running them.")

    def open_logs(self):
        path = config_home() / "sc3-rgb-plus/logs"
        if path.is_dir():
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(path)))
        else:
            self.message("There are no firmware logs yet.")

    def open_zone_test(self):
        count = self.hardware.get("zone_count", 0)
        if not count or self.zone_dialog is not None or self.firmware_busy:
            return
        dialog = ZoneTestDialog(self, count)
        self.zone_dialog = dialog
        dialog.identify.connect(lambda index: self.bridge.send("identify_zone", index=index))
        dialog.compare.connect(lambda: self.bridge.send("compare_zone_colors"))
        dialog.finished.connect(self.close_zone_test)
        dialog.open()
        dialog.select(0)

    def close_zone_test(self, *_):
        if self.zone_dialog is not None:
            self.bridge.send("finish_zone_test")
            self.zone_dialog.deleteLater()
            self.zone_dialog = None

    def main_firmware_target(self):
        return "rgb_zones_cbtn_smooth" if self.hardware.get("zones_install") else "rgb"

    def zones_firmware_action(self):
        profile = self.hardware.get("profile") or {}
        return "Update RGB Zones (LIN2)" if profile.get("firmware") == "rgb_zones" else "Install RGB Zones (LIN2)"

    def choose_firmware(self, target):
        build_dir = PROJECT / "build"
        local_zones = target in ("rgb_zones", "rgb_zones_cbtn", "rgb_zones_cbtn_smooth")
        folder = build_dir if local_zones and build_dir.is_dir() else Path.home()
        types = "RGB Zones image (*.mva *.MVA)" if local_zones else "Firmware (*.mva *.MVA *.zip)"
        path, _ = QFileDialog.getOpenFileName(self, tr("Select SC3 firmware"), str(folder), tr(types),
                                            options=QFileDialog.Option.DontUseNativeDialog)
        if path:
            self.begin_firmware(target, path)

    def begin_firmware(self, target, path=None):
        if self.firmware_busy:
            return
        title = {
            "rgb": "Restore RGB+ 1.5" if self.hardware.get("zones_rollback") or self.hardware.get("recovery") else "Install RGB+ Firmware",
            "rgb_zones": "Restore RGB Zones (LIN1)",
            "rgb_zones_cbtn": self.zones_firmware_action(),
            "rgb_zones_cbtn_smooth": self.zones_firmware_action(),
            "stock": "Restore Original Firmware",
        }[target]
        self.firmware_busy = True
        self.firmware_dialog = FirmwareDialog(self, title)
        self.firmware_dialog.finished.connect(self.close_firmware_dialog)
        self.firmware_dialog.open()
        self.bridge.send("prepare_firmware", target=target, path=path)

    def close_firmware_dialog(self, *_):
        if self.firmware_dialog is not None:
            self.firmware_dialog.deleteLater()
            self.firmware_dialog = None

    def confirm_firmware(self, event):
        dialog = self.firmware_dialog
        if dialog is None:
            self.bridge.send("discard_firmware")
            return
        dialog.progress(0, event["summary"])
        prompt = QMessageBox(QMessageBox.Icon.Question, dialog.windowTitle(),
                              tr("Write {target} to the connected FIFINE SC3?", target=from_backend(event["target"])),
                              QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.Cancel, dialog)
        prompt.setInformativeText(tr("The mixer will restart. Keep the USB cable connected until verification completes."))
        prompt.button(QMessageBox.StandardButton.Yes).setText(tr("Yes"))
        prompt.button(QMessageBox.StandardButton.Cancel).setText(tr("Cancel"))
        prompt.setDefaultButton(QMessageBox.StandardButton.Cancel)
        if prompt.exec() == QMessageBox.StandardButton.Yes:
            self.bridge.send("start_firmware")
        else:
            self.bridge.send("discard_firmware")
            self.firmware_busy = False
            dialog.finish("Cancelled. The firmware was not written.", False)
            dialog.reject()

    def message(self, text):
        localize_detail(self.transfer, "text", text, inline=True)
        localize_detail(self.transfer, "toolTip", text)

    def sync_status(self):
        connected = self.hardware.get("connected", False)
        recovery = self.hardware.get("recovery", False)
        profile = self.hardware.get("profile") or {}
        status = "Recovery mode" if recovery else "Connected" if connected else "Disconnected"
        self.connection_text.setText(f"●  {tr(status)}")
        self.connection_text.setStyleSheet(f"color: {'#ffb94c' if recovery else '#45e67c' if connected else '#b0b0b0'};")
        detail = self.hardware.get("detail", "Checking the device.")
        localize_detail(self.health, "text", detail)
        localize_detail(self.health, "toolTip", detail)
        version = {"stock": "Stock V22", "rgb14": "RGB+ 1.4", "rgb15": "RGB+ 1.5",
                   "rgb_zones": "RGB Zones"}.get(profile.get("firmware"), "—")
        if profile.get("line_in_route") is not None:
            version = "RGB Zones + Line In"
        if profile.get("interrupt_toggle_fixed"):
            version = "RGB Zones + Line In · LIN2 · 103 steps" if profile.get("smooth_brightness") else "RGB Zones + Line In · LIN2"
        localize(self.fw_version, "text", "FW: {version}", version=tr(version))
        localize(self.usb_text, "text", "∿  Connected to FIFINE SC3" if connected else "∿  Connect FIFINE SC3")
        self.usb_text.setStyleSheet("color: #45e67c;" if connected else "color: #b0b0b0;")
        hid = "HID Ready" if profile else "Recovery" if recovery else "USB access required" if connected else "HID unavailable"
        localize(self.hid_text, "text", hid)
        supported = profile.get("firmware") in ("rgb15", "rgb_zones") and profile.get("cbtn") == 4
        self.shortcuts.setEnabled(supported)
        self.check_button_input.setEnabled(supported)
        if self.hardware.get("shortcuts_active"):
            shortcut_status = "Custom A–D application shortcuts are active."
            if self.hardware.get("button_transport") == "direct_usb":
                shortcut_status += " Direct USB input."
            elif self.hardware.get("button_transport") == "windows_hid":
                shortcut_status += " Windows HID input."
        elif self.settings.get("shortcuts") and (problem := self.hardware.get("shortcut_problem")):
            shortcut_status = f"Reconnecting the CUSTOM button stream: {problem}"
        elif supported and self.settings.get("shortcuts"):
            shortcut_status = "Waiting for the CUSTOM button USB interface."
        elif supported:
            shortcut_status = "Original SC3 button behavior is active."
        elif connected and not profile and not recovery:
            shortcut_status = detail
        else:
            shortcut_status = "RGB+ Firmware 1.5 (CBTN v4) is required for Custom Button Shortcuts."
        localize_detail(self.shortcut_detail, "text", shortcut_status)
        can_update = self.hardware.get("update", False)
        can_install_zones = self.main_firmware_target() == "rgb_zones_cbtn_smooth"
        can_rollback = self.hardware.get("zones_rollback", False)
        can_prepare = can_update or can_install_zones or can_rollback
        self.enable_rgb.setVisible(can_update or can_install_zones)
        localize(self.enable_rgb, "text", self.zones_firmware_action() if can_install_zones else "Enable RGB Control")
        self.custom_update.setVisible(can_update and not supported)
        action = (self.zones_firmware_action() if can_install_zones else "Restore RGB+ 1.5" if can_rollback else "Update Firmware")
        localize(self.fw_update, "text", action)
        localize(self.fw_file, "text", "Choose LIN2 File…" if can_install_zones else "Choose Firmware File…")
        self.fw_update.setEnabled(can_prepare)
        self.fw_file.setEnabled(can_prepare)
        self.fw_rollback.setVisible(can_install_zones and (can_rollback or (recovery and can_update)))
        localize(self.current_fw, "text", "Current: {version}", version=tr(status if recovery else version))
        if recovery:
            localize(self.fw_help, "text", "Recovery mode: keep the SC3 on its original USB port. Install LIN2, restore RGB+ 1.5, or restore Stock V22.")
        elif can_install_zones:
            localize(self.fw_help, "text", "Downloads verified LIN2 and prepares the 103-step brightness image.")
        elif can_update and not recovery:
            localize(self.fw_help, "text", "Install RGB+ 1.5 first, then RGB Zones (LIN2).")
        else:
            localize_detail(self.fw_help, "text", detail)
        self.restore_button.setEnabled(self.hardware.get("restore", False))
        self.restore_file.setEnabled(self.hardware.get("restore", False))
        self.lin2_file.setEnabled(self.hardware.get("zones_install", False))
        self.lin1_rollback.setVisible(self.hardware.get("lin1_rollback", False))
        can_test_zones = bool(self.hardware.get("zone_count"))
        self.zone_test_button.setEnabled(can_test_zones)
        if self.zone_dialog is not None:
            if can_test_zones:
                self.zone_dialog.sync(self.hardware.get("zone_test"))
            else:
                self.zone_dialog.reject()
        self.sync_light_detail()
        self.sync_flash_hint()
        self.sync_zone_hint()
        self.sync_animation()
        self.sync_line_in(profile, connected, recovery)

    def sync_line_in(self, profile, connected, recovery):
        ready = self.hardware.get("line_in_available", False)
        reported = profile.get("line_in_route")
        active = reported or self.settings.get("line_in_route", "both")
        with QSignalBlocker(self.line_in_select):
            self.line_in_select.setCurrentIndex(max(0, self.line_in_select.findData(active)))
        self.line_in_select.setEnabled(ready)
        self.line_in_updates.setVisible(connected and reported is None)
        if problem := self.hardware.get("line_in_problem"):
            localize_detail(self.line_in_status, "text", problem)
        elif ready:
            localize(self.line_in_status, "text", "Demo · simulated routing" if self.demo else "Your choice is restored when the mixer reconnects.")
        elif reported is not None:
            localize(self.line_in_status, "text", "SC3 control is unavailable")
        elif connected and not recovery:
            localize(self.line_in_status, "text", "Requires the updated RGB Zones firmware with Line In routing.")
        else:
            localize(self.line_in_status, "text", "Connect your FIFINE SC3 over USB")

    def sync_state(self, event):
        next_settings = event["settings"]
        first = not self.settings
        presets_changed = self.settings.get("presets") != next_settings.get("presets")
        accept = first or self.take_light
        self.settings = next_settings
        self.hardware = event["hardware"]
        language = self.settings.get("language", "en")
        with QSignalBlocker(self.language_select):
            self.language_select.setCurrentIndex(1 if language == "ru" else 0)
        translated = set_language(language)
        if translated:
            retranslate(self)
            self.mixer.sync_tooltip()
            with QSignalBlocker(self.zone_select):
                for index, name in enumerate(ZONE_NAMES):
                    self.zone_select.setItemText(index, tr(name))
            with QSignalBlocker(self.line_in_select):
                for index, (_, title) in enumerate(LINE_IN_ROUTES):
                    self.line_in_select.setItemText(index, tr(title))
        if accept:
            self.take_light = self.adding = False
            self.selected = self.settings.get("selected")
            self.draft = deepcopy(self.settings["lighting"])
            localize(self.preset_hint, "text", "Changes save with Apply")
        if accept or translated:
            self.sync_lighting()
        if presets_changed or accept or translated:
            self.render_presets()
        for switch, key in ((self.shortcuts, "shortcuts"), (self.autostart, "autostart"), (self.check_updates, "check_updates")):
            with QSignalBlocker(switch):
                switch.setChecked(self.settings.get(key, False))
        for pad, value in self.actions.items():
            action = self.settings.get("actions", {}).get(pad)
            value.setText(action["name"] if action else tr("Not assigned"))
            value.setToolTip(action["path"] if action else "")
            self.app_tests[pad].setEnabled(bool(action))
        self.sync_status()
        if not self.autocheck_done:
            self.autocheck_done = True
            if not self.demo and self.settings.get("check_updates"):
                self.start_update_check()

    def receive(self, event):
        kind = event.get("type")
        detail = event.get("detail", "")
        if kind == "state":
            self.sync_state(event)
        elif kind == "button":
            summary = f"CUSTOM {event['button']} · USB event #{event.get('count', 1)}"
            localize_detail(self.usb_event_detail, "text", summary)
            self.message(summary)
        elif kind == "button_diagnostic":
            localize(self.button_diagnostic, "text",
                     "Mixer counter: {counter} · Last button: {button} · App USB events: {received} · Shortcuts: {mode}",
                     counter=event["counter"], button=event.get("button") or "—",
                     received=event["received"], mode="ON" if event["enabled"] else "OFF")
        elif kind == "action_result":
            attempt = event["attempt"]
            if attempt >= self.latest_action_attempt:
                self.latest_action_attempt = attempt
                summary = f"CUSTOM {event['button']} · {detail}"
                localize_detail(self.launch_detail, "text", summary)
                self.launch_detail.setStyleSheet("color: #ff8884;" if event.get("status") == "failed" else "")
                self.message(summary)
        elif kind == "animation_frame":
            self.show_animation_frame(event)
        elif kind == "demo_color" and self.draft["effect"] != ZONE_EFFECT and self.draft["effect"] not in ANIMATION_HINTS:
            self.mixer.set_light(QColor(*event["color"]), 100, self.draft["enabled"])
        elif kind == "update_check":
            localize_detail(self.update_detail, "text", detail)
        elif kind == "prepared":
            self.confirm_firmware(event)
        elif kind == "progress" and self.firmware_dialog:
            self.firmware_dialog.progress(event["percent"], detail)
        elif kind in ("firmware_done", "firmware_error", "backend_error"):
            self.firmware_busy = False
            if self.firmware_dialog:
                self.firmware_dialog.finish(detail, kind == "firmware_done")
            self.message(detail)
            if kind == "backend_error":
                localize_detail(self.health, "text", detail)
                if self.zone_dialog is not None:
                    self.zone_dialog.show_error(detail)
        elif kind in ("note", "error"):
            if kind == "error":
                self.take_light = False
                if self.zone_dialog is not None:
                    self.zone_dialog.show_error(detail)
            self.message(detail)


def open_guard(window):
    runtime = QStandardPaths.writableLocation(QStandardPaths.StandardLocation.RuntimeLocation)
    if WINDOWS:
        user = hashlib.sha256(str(config_home()).casefold().encode()).hexdigest()[:24]
        name = f"sc3-rgb-plus-{user}"
    else:
        name = str(Path(runtime) / "sc3-rgb-plus.sock") if runtime else f"sc3-rgb-plus-{os.getuid()}"
    peer = QLocalSocket()
    peer.connectToServer(name)
    if peer.waitForConnected(150):
        peer.write(b"open\n")
        peer.waitForBytesWritten(200)
        return None
    server = QLocalServer(window)
    server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
    if not server.listen(name):
        QLocalServer.removeServer(name)
        if not server.listen(name):
            return server

    def activate():
        connection = server.nextPendingConnection()
        if connection:
            window.show_window()
            connection.disconnectFromServer()
            connection.deleteLater()

    server.newConnection.connect(activate)
    return server


def main(*, launcher=None):
    if launcher is None and getattr(sys, "frozen", False):
        launcher = str(Path(sys.executable).resolve())
    parser = argparse.ArgumentParser(prog=Path(launcher).name if launcher else None,
                                     description="FIFINE SC3 RGB+")
    parser.add_argument("--demo", action="store_true", help="Preview with simulated USB; no device access")
    parser.add_argument("--start-hidden", action="store_true", help="Start in the system tray")
    args = parser.parse_args()
    app = QApplication(["sc3-rgb-plus"])
    app.setStyle("Fusion")
    app.setApplicationName(NAME)
    app.setDesktopFileName("sc3-rgb-plus")
    icon = QIcon(str(ASSETS / "fifine_sc3_rgb_plus.png"))
    app.setWindowIcon(icon)
    exe = backend_path()
    if exe is None:
        QMessageBox.critical(None, NAME, tr("Rust backend is missing. Build it in the project folder with cargo build --release --locked."))
        return 1
    bridge = Bridge(exe, args.demo)
    window = Window(bridge, icon, args.demo, launcher)
    server = open_guard(window) if not args.demo else None
    if not args.demo and server is None:
        return 0
    app.setQuitOnLastWindowClosed(True)
    app.aboutToQuit.connect(bridge.stop)
    bridge.start()
    if not args.start_hidden or window.tray is None:
        window.show()
    elif not QSystemTrayIcon.isSystemTrayAvailable():
        window.showMinimized()
    return app.exec()
