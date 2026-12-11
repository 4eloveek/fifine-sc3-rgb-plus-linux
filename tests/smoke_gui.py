"""End-to-end smoke check: Qt widgets connected to the real Rust demo process."""

import sys
import time
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

from PySide6.QtCore import QPoint, Qt
from PySide6.QtGui import QColor, QIcon
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication, QColorDialog, QInputDialog, QPushButton

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from sc3rgb.app import ASSETS, Bridge, Window, backend_path


def until(predicate):
    deadline = time.monotonic() + 4
    while not predicate():
        assert time.monotonic() < deadline, "The connected demo did not reach the expected state"
        QTest.qWait(20)


# Centers of the controls in the original mixer photo, in USB zone order.
BUTTON_CENTERS = (
    (1040, 489), (1000, 335), (970, 192), (1071, 617), (940, 683), (803, 690),
    (661, 701), (513, 706), (316, 644), (282, 504), (245, 332), (219, 171),
)


def mixer_point(mixer, x, y):
    rect = mixer.image_rect()
    return QPoint(round(rect.x() + x * rect.width() / 1209), round(rect.y() + y * rect.height() / 875))


def click_mixer(mixer, center):
    QTest.mouseClick(mixer, Qt.MouseButton.LeftButton, pos=mixer_point(mixer, *center))


def preview_sample(mixer, position):
    image = mixer.grab().toImage()
    point = mixer_point(mixer, *position)
    ratio = image.devicePixelRatio()
    return image.pixelColor(round(point.x() * ratio), round(point.y() * ratio))


def main():
    app = QApplication([])
    app.setStyle("Fusion")
    executable = backend_path()
    assert executable, "Build the Rust backend first"
    bridge = Bridge(executable, True)
    frames = []
    bridge.event.connect(lambda event: frames.append(event) if event["type"] in ("demo_color", "demo_zone_colors") else None)
    window = Window(bridge, QIcon(str(ASSETS / "fifine_sc3_rgb_plus.png")), True)
    window.show()
    bridge.start()
    try:
        until(lambda: window.settings and window.hardware.get("profile", {}).get("buttons"))
        assert window.settings["language"] == "en" and window.tabs[0].text() == "Custom Buttons"
        assert len(window.preset_cards) == 6
        assert [edit.text() for edit in window.rgb] == ["255", "120", "0"]
        window.rgb[0].setFocus()
        window.rgb[0].selectAll()
        QTest.keyClicks(window.rgb[0], "12")
        until(lambda: window.hex_field.text() == "#0C7800")
        window.effect_buttons["breathing"].click()
        window.speed.setValue(62)
        window.brightness.setValue(73)
        window.apply_button.click()
        until(lambda: window.settings["lighting"]["brightness"] == 73)
        assert window.settings["lighting"]["speeds"][0] == 62
        assert window.settings["lighting"]["effect"] == "breathing"
        assert window.settings["lighting"]["color"] == [12, 120, 0]
        assert len(window.settings["presets"]) == 7

        window.stop_light()
        until(lambda: window.hardware.get("lighting_stopped"))
        assert window.settings["lighting"]["enabled"]
        window.effect_buttons["static"].click()
        until(lambda: not window.hardware.get("lighting_stopped"))

        window.open_settings()
        window.shortcuts.click()
        until(lambda: window.hardware.get("shortcuts_active"))
        tests = [button for button in window.findChildren(QPushButton) if button.text() == "Test"]
        assert len(tests) == 4
        for pad, test_button in zip("ABCD", tests):
            test_button.click()
            until(lambda: f"CUSTOM {pad} · USB event" in window.transfer.text())
        tests[0].click()
        until(lambda: window.usb_event_detail.text() == "CUSTOM A · USB event #2")
        tests[0].click()
        until(lambda: window.usb_event_detail.text() == "CUSTOM A · USB event #3")
        window.shortcuts.click()
        until(lambda: not window.hardware.get("shortcuts_active"))
        assert "Original" in window.shortcut_detail.text()
        bridge.send("set_action", button="A", action={"name": "Sample", "path": "/usr/bin/true"})
        until(window.app_tests["A"].isEnabled)
        window.app_tests["A"].click()
        until(lambda: window.launch_detail.text() == "CUSTOM A · Demo · would launch Sample")
        assert window.usb_event_detail.text() == "CUSTOM A · USB event #3"

        window.stack.setCurrentIndex(0)
        window.more_actions["two_tone_fade"].trigger()
        assert window.two_tone_panel.isVisible() and window.speed_panel.isVisible()
        assert window.effect_group.checkedButton() is None
        with patch.object(QColorDialog, "getColor", return_value=QColor("#0A32C8")):
            window.secondary_button.click()
        window.speed.setValue(76)
        window.apply_button.click()
        until(lambda: window.settings["lighting"]["secondary_color"] == [10, 50, 200])
        saved_preset = window.settings["selected"]
        window.effect_buttons["static"].click()
        window.select_preset(saved_preset)
        assert window.more_actions["two_tone_fade"].isChecked()
        assert window.secondary_button.text() == "#0A32C8" and window.speed.value() == 76

        window.more_actions["button_flash"].trigger()
        assert window.button_flash_panel.isVisible() and not window.speed_panel.isVisible()
        assert "whole mixer" in window.button_flash_hint.text()
        assert "Enable Custom Button Shortcuts" in window.button_flash_hint.text()
        with patch.object(QColorDialog, "getColor", return_value=QColor("#0EBC45")):
            window.flash_color_buttons[3].click()
        window.brightness.setValue(100)
        window.apply_button.click()
        until(lambda: window.settings["lighting"]["effect"] == "button_flash")
        assert window.settings["lighting"]["button_colors"][3] == [14, 188, 69]
        assert window.settings["presets"][saved_preset]["lighting"]["button_colors"][3] == [14, 188, 69]
        window.open_settings()
        window.shortcuts.click()
        until(lambda: window.hardware.get("shortcuts_active"))
        tests[3].click()
        until(lambda: window.mixer.color.name() == "#0ebc45")
        idle = QColor(*window.draft["color"]).name()
        until(lambda: window.mixer.color.name() == idle)

        window.stop_light()
        until(lambda: window.hardware.get("lighting_stopped"))
        saved = window.settings
        window.settings_stack.setCurrentIndex(1)
        window.zone_test_button.click()
        zones = window.zone_dialog
        until(lambda: zones.position.text().startswith("Zone 0 "))
        assert zones.position.text().endswith("CUSTOM B")
        assert not zones.previous.isEnabled()
        for index in range(1, 12):
            zones.next.click()
            until(lambda: zones.position.text().startswith(f"Zone {index} "))
        assert not zones.next.isEnabled()
        zones.previous.click()
        until(lambda: zones.position.text().startswith("Zone 10 "))
        zones.palette.click()
        until(lambda: zones.position.text() == "12 colors at once")
        bridge.send("demo_button", button="A")
        until(lambda: "CUSTOM A · USB event #4" in window.usb_event_detail.text())
        assert zones.position.text() == "12 colors at once"
        zones.palette.click()
        until(lambda: zones.position.text().startswith("Zone 10 "))
        zones.reject()
        until(lambda: window.hardware.get("zone_test") is None)
        assert window.settings == saved and window.hardware["lighting_stopped"]

        click_mixer(window.mixer, BUTTON_CENTERS[9])
        assert window.stack.currentIndex() == 0 and window.more_actions["rgb_zones"].isChecked()
        assert window.zone_panel.isVisible() and not window.speed_panel.isVisible()
        assert [window.zone_select.itemText(i) for i in range(window.zone_select.count())] == [
            "CUSTOM B", "Change Voice", "RGB + Lower LED", "CUSTOM D", "Line Out", "Headphone",
            "Line In", "Mic", "CUSTOM C", "CUSTOM A", "ELECTRIC (Auto-Tune)", "48V",
        ]
        assert window.zone_select.currentText() == "CUSTOM A"
        assert window.brightness_title.text() == "Zone Brightness"
        for index, center in enumerate(BUTTON_CENTERS):
            click_mixer(window.mixer, center)
            assert window.zone_select.currentIndex() == index == window.mixer.selected_zone
        click_mixer(window.mixer, (580, 320))  # A fader is not an RGB button.
        assert window.zone_select.currentIndex() == 11
        click_mixer(window.mixer, (755, 795))
        assert window.zone_select.currentIndex() == 2  # Lower light shares the RGB button's zone.

        for index, hex_color in ((0, "#F02010"), (2, "#1664EE"), (9, "#3F80C1")):
            click_mixer(window.mixer, BUTTON_CENTERS[index])
            window.hex_field.setFocus()
            window.hex_field.selectAll()
            QTest.keyClicks(window.hex_field, hex_color)
        assert window.hex_field.text() == "#3F80C1"
        a_before = preview_sample(window.mixer, (300, 551))
        b_before = preview_sample(window.mixer, (1040, 531))
        assert a_before.blue() > a_before.red() + 70
        assert b_before.red() > b_before.blue() + 130
        window.brightness.setValue(50)
        assert preview_sample(window.mixer, (300, 551)).blue() < a_before.blue() - 40
        assert preview_sample(window.mixer, (1040, 531)) == b_before
        click_mixer(window.mixer, BUTTON_CENTERS[2])
        lower_before = preview_sample(window.mixer, (755, 795))
        window.brightness.setValue(25)
        assert preview_sample(window.mixer, (755, 795)).blue() < lower_before.blue() - 50
        click_mixer(window.mixer, BUTTON_CENTERS[0])
        assert window.brightness.value() == 100
        click_mixer(window.mixer, BUTTON_CENTERS[9])
        assert window.brightness.value() == 50

        window.add_preset()
        with patch.object(QInputDialog, "getText", return_value=("Board zones", True)):
            window.apply_button.click()
        until(lambda: window.settings["lighting"]["effect"] == "rgb_zones")
        palette_preset = window.settings["selected"]
        saved_palette = [[255, 120, 0] for _ in range(12)]
        saved_palette[0], saved_palette[2], saved_palette[9] = [240, 32, 16], [22, 100, 238], [63, 128, 193]
        levels = [100] * 12
        levels[2], levels[9] = 25, 50
        preset = window.settings["presets"][palette_preset]
        assert preset["name"] == "Board zones" and preset["lighting"]["zone_colors"] == saved_palette
        assert preset["lighting"]["zone_brightness"] == levels
        assert window.settings["lighting"]["zone_colors"] == saved_palette
        assert window.settings["lighting"]["color"] == saved["lighting"]["color"]
        assert window.settings["lighting"]["brightness"] == saved["lighting"]["brightness"]
        palette_frame = [rgb.copy() for rgb in saved_palette]
        palette_frame[2], palette_frame[9] = [6, 25, 60], [32, 64, 97]
        until(lambda: frames and frames[-1].get("colors") == palette_frame)

        window.select_preset(0)
        until(lambda: frames[-1].get("color") == [255, 255, 255])
        assert not window.zone_panel.isVisible() and window.mixer.selected_zone is None
        assert window.brightness_title.text() == "Brightness"
        window.select_preset(palette_preset)
        until(lambda: frames[-1].get("colors") == palette_frame)
        assert window.zone_panel.isVisible() and window.hex_field.text() == "#3F80C1"
        assert window.brightness.value() == 50
        click_mixer(window.mixer, (755, 795))
        assert window.hex_field.text() == "#1664EE" and window.brightness.value() == 25

        window.resize(1060, 660)
        QTest.qWait(50)
        assert window.mixer.mapToGlobal(QPoint(0, window.mixer.height())).y() <= window.mixer_hint.mapToGlobal(QPoint()).y()
        viewport = window.lighting_scroll.viewport()
        slider_bottom = viewport.mapFromGlobal(window.brightness.mapToGlobal(window.brightness.rect().bottomRight()))
        assert viewport.rect().contains(slider_bottom)
        click_mixer(window.mixer, BUTTON_CENTERS[0])
        assert window.zone_select.currentText() == "CUSTOM B" and window.brightness.value() == 100

        # Language changes keep the current page, zone, and an unsaved edit.
        window.brightness.setValue(67)
        draft = deepcopy(window.draft)
        window.open_settings(2)
        window.language_select.setCurrentIndex(window.language_select.findData("ru"))
        until(lambda: window.settings["language"] == "ru" and window.tabs[0].text() == "Кнопки CUSTOM")
        assert window.settings_stack.currentIndex() == 2 and window.draft == draft
        assert window.brightness_title.text() == "Яркость зоны" and window.mixer.selected_zone == 0
        assert window.zone_select.itemText(2) == "RGB и нижний светодиод"
        assert window.more_actions["rgb_zones"].text() == "Зоны RGB"
        assert window.apply_button.text().endswith("Применить")
        assert "имитация USB" in window.health.text()
        assert "событие USB №4" in window.usb_event_detail.text()
        assert "будет запущено: Sample" in window.launch_detail.text()

        # Russian firmware/version labels and the longer lighting-off status must
        # fit beside the mixer preview at the minimum window size.
        window.light_switch.click()
        until(lambda: not window.settings["lighting"]["enabled"])
        sidebar = window.sidebar_scroll
        sidebar_view = sidebar.viewport()
        until(lambda: sidebar.widget().width() == sidebar_view.width()
              and sidebar.horizontalScrollBar().maximum() == 0
              and window.light_detail.height() >= window.light_detail.heightForWidth(window.light_detail.width()))
        for widget in (window.mixer, window.light_detail, window.autostart, window.fw_version):
            left = widget.mapTo(sidebar_view, QPoint()).x()
            assert 0 <= left and left + widget.width() <= sidebar_view.width()
        window.light_switch.click()
        until(lambda: window.settings["lighting"]["enabled"])

        # Simulate the status that the backend reports after booting ordinary RGB+ 1.5.
        demo_hardware = window.hardware
        window.hardware = {**demo_hardware, "zones_install": True, "zones_rollback": False, "update": False}
        window.open_settings(1)
        window.sync_status()
        assert window.fw_update.text() == "Установить RGB Zones" and window.fw_update.isEnabled()
        with patch.object(bridge, "send", wraps=bridge.send) as sent:
            window.fw_update.click()
            sent.assert_called_once_with("prepare_firmware", target="rgb_zones", path=None)
        until(lambda: not window.firmware_busy)
        assert "Сначала подключите совместимую FIFINE SC3" in window.firmware_dialog.detail.text()
        window.firmware_dialog.reject()
        window.hardware = {**demo_hardware, "zones_rollback": True}
        window.sync_status()
        assert window.fw_update.text() == "Вернуть RGB+ 1.5"
        window.hardware = demo_hardware
        window.language_select.setCurrentIndex(window.language_select.findData("en"))
        until(lambda: window.settings["language"] == "en" and window.tabs[0].text() == "Custom Buttons")
        assert window.zone_select.itemText(2) == "RGB + Lower LED" and window.draft == draft
        assert "Connect a compatible FIFINE SC3" in window.transfer.text()
        print("Qt + Rust: presets, effects, CUSTOM A–D, clickable mixer, firmware dialog and live language switching passed")
    finally:
        bridge.stop()
        window.close()


if __name__ == "__main__":
    main()
