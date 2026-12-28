"""Qt + Rust demo check. Pass the package's private app directory to test an install."""

import sys
import time
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

installed = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else None
if installed:
    sys.path[:0] = [str(installed), str(installed / "vendor")]
else:
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from PySide6.QtCore import QPoint, Qt
from PySide6.QtGui import QColor, QIcon, QPixmap
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication, QColorDialog, QFileDialog, QInputDialog, QPushButton

from sc3rgb.app import ASSETS, BACKEND_NAME, SPEED_INDEX, Bridge, Window, backend_path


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


def check_zone_animations(window, frames):
    window.stack.setCurrentIndex(0)
    for effect in ("rainbow_wave", "matrix", "color_matrix", "ripple"):
        start = len(frames)
        window.more_actions[effect].trigger()
        assert window.speed_panel.isVisible() and window.animation_hint.isVisible()
        assert not window.zone_panel.isVisible()
        assert window.color_fields.isEnabled() == (effect == "ripple")

        def distinct_frames():
            return {tuple(map(tuple, event["colors"])) for event in frames[start:]
                    if event.get("effect") == effect and "colors" in event}

        until(lambda: window.animation_preview == (effect, True) and len(distinct_frames()) >= 3)
        until(lambda: any(len(set(frame)) >= 3 for frame in distinct_frames()))
        assert len(window.mixer.zone_levels) == 12 and window.mixer.selected_zone is None
        if effect == "color_matrix":
            assert all(len(set(frame)) == 12 and all(any(rgb) for rgb in frame) for frame in distinct_frames())
            assert all(window.mixer.zone_levels)
        if effect == "rainbow_wave":
            lit = preview_sample(window.mixer, (755, 795))
            window.brightness.setValue(0)
            until(lambda: window.mixer.zone_levels == (0,) * 12)
            unlit = preview_sample(window.mixer, (755, 795))
            assert max(lit.red(), lit.green(), lit.blue()) > unlit.lightness() + 100
            window.brightness.setValue(100)

    window.set_color(QColor("#3264EA"))
    window.speed.setValue(78)
    window.brightness.setValue(63)
    window.add_preset()
    with patch.object(QInputDialog, "getText", return_value=("Ripples", True)):
        window.apply_button.click()
    until(lambda: window.settings["lighting"]["effect"] == "ripple" and window.settings["lighting"]["brightness"] == 63)
    preset = window.settings["selected"]
    assert window.settings["presets"][preset]["lighting"]["speeds"][SPEED_INDEX["ripple"]] == 78
    window.select_preset(0)
    until(lambda: frames[-1].get("color") == [255, 255, 255])
    assert window.animation_preview is None and not window.mixer.zone_levels
    window.select_preset(preset)
    until(lambda: window.animation_preview == ("ripple", True))
    assert window.speed.value() == 78 and window.brightness.value() == 63 and window.hex_field.text() == "#3264EA"
    window.stop_light()
    until(lambda: window.hardware.get("lighting_stopped"))
    assert window.animation_preview is None and not window.mixer.zone_levels


def main():
    app = QApplication([])
    app.setStyle("Fusion")
    executable = backend_path()
    assert executable, "Build the Rust backend first"
    if installed:
        assert Path(executable) == installed / BACKEND_NAME
        assert ASSETS == installed / "sc3rgb/assets"
        for name in ("fifine_sc3_rgb_plus", "sc3_mixer_base", "sc3_rgb_mask", "sc3_rgb_glow_mask"):
            assert not QPixmap(str(ASSETS / f"{name}.png")).isNull(), f"Missing image: {name}"
    bridge = Bridge(executable, True)
    frames = []
    bridge.event.connect(lambda event: frames.append(event)
                         if event["type"] in ("demo_color", "demo_zone_colors", "animation_frame") else None)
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
        diagnostics = []
        bridge.event.connect(lambda event: diagnostics.append(event)
                             if event["type"] == "button_diagnostic" else None)
        for check in range(2):
            window.check_button_input.click()
            until(lambda: len(diagnostics) == check + 1)
            assert diagnostics[-1] == {"type": "button_diagnostic", "counter": 6,
                                       "button": None, "enabled": True, "received": 6}
            assert window.usb_event_detail.text() == "CUSTOM A · USB event #3"
        assert "App USB events: 6" in window.button_diagnostic.text()
        window.shortcuts.click()
        until(lambda: not window.hardware.get("shortcuts_active"))
        assert "Original" in window.shortcut_detail.text()
        bridge.send("set_action", button="A", action={"name": "Sample", "path": str(Path(sys.executable).resolve())})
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
        assert viewport.rect().contains(slider_bottom), (
            viewport.rect(), slider_bottom, window.size(), window.font().toString(),
            [(type(item.widget()).__name__, item.widget().size(), item.widget().minimumSizeHint())
             for item in (window.lighting_controls.itemAt(i) for i in range(window.lighting_controls.count()))
             if item.widget() and item.widget().isVisible()],
        )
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
        assert [window.more_actions[code].text() for code in ("rainbow_wave", "matrix", "ripple")] == [
            "Бегущая радуга", "Матрица", "Расходящаяся волна",
        ]
        assert window.more_actions["color_matrix"].text() == "Цветная матрица"
        assert window.apply_button.text().endswith("Применить")
        assert "имитация USB" in window.health.text()
        assert "событие USB №4" in window.usb_event_detail.text()
        assert "будет запущено: Sample" in window.launch_detail.text()
        assert window.check_button_input.text() == "Проверить события кнопок"
        assert "Событий USB в приложении: 6" in window.button_diagnostic.text()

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

        window.open_settings(3)
        routes = window.line_in_select
        assert window.tabs[3].text() == "Звук" and routes.isEnabled()
        assert routes.currentData() == "both"
        assert routes.itemText(1) == "Только в наушники" and routes.itemText(2) == "Только в USB-микрофон"
        for route in ("headphones", "both", "usb_mic"):
            routes.activated.emit(routes.findData(route))
            until(lambda: window.settings["line_in_route"] == route
                  and window.hardware["profile"]["line_in_route"] == route and routes.currentData() == route)
        reconnect_events = []
        bridge.event.connect(reconnect_events.append)
        window.reconnect()
        until(lambda: any(event["type"] == "state" for event in reconnect_events))
        assert window.settings["line_in_route"] == "usb_mic" and routes.currentData() == "usb_mic"

        # Simulate the status that the backend reports after booting ordinary RGB+ 1.5.
        demo_hardware = window.hardware
        legacy_profile = {**demo_hardware["profile"], "line_in_route": None, "interrupt_toggle_fixed": False, "smooth_brightness": False}
        window.hardware = {**demo_hardware, "profile": legacy_profile, "line_in_available": False,
                           "zones_install": True, "zones_rollback": True}
        window.sync_status()
        assert not routes.isEnabled() and window.line_in_updates.isVisible()
        window.line_in_updates.click()
        assert window.settings_stack.currentIndex() == 1 and window.fw_update.text() == "Обновить RGB Zones до LIN2"
        assert window.fw_rollback.isVisible()
        window.hardware = {**window.hardware, "profile": {**legacy_profile, "firmware": "rgb15"},
                           "zones_rollback": False, "update": False}
        window.open_settings(1)
        window.sync_status()
        assert window.fw_update.text() == "Установить RGB Zones (LIN2)" and window.fw_update.isEnabled()
        with patch.object(bridge, "send", wraps=bridge.send) as sent:
            window.fw_update.click()
            sent.assert_called_once_with("prepare_firmware", target="rgb_zones_cbtn_smooth", path=None)
        until(lambda: not window.firmware_busy)
        assert "Сначала подключите совместимую FIFINE SC3" in window.firmware_dialog.detail.text()
        assert window.firmware_dialog.windowTitle() == "Установить RGB Zones (LIN2)"
        window.firmware_dialog.reject()
        window.hardware = {**demo_hardware, "profile": None, "recovery": True, "update": True,
                           "zones_install": True, "zones_rollback": False, "restore": True}
        window.sync_status()
        assert window.fw_update.text() == "Установить RGB Zones (LIN2)"
        assert window.fw_rollback.isVisible() and "Режим восстановления" in window.fw_help.text()
        with patch.object(bridge, "send", wraps=bridge.send) as sent:
            window.fw_rollback.click()
            sent.assert_called_once_with("prepare_firmware", target="rgb", path=None)
        until(lambda: not window.firmware_busy)
        assert window.firmware_dialog.windowTitle() == "Вернуть RGB+ 1.5"
        window.firmware_dialog.reject()
        window.hardware = {**demo_hardware, "zones_rollback": True}
        window.sync_status()
        assert window.fw_update.text() == "Вернуть RGB+ 1.5"
        window.hardware = {**demo_hardware, "profile": {**demo_hardware["profile"], "interrupt_toggle_fixed": False,
                                                         "smooth_brightness": False},
                           "zones_install": True, "lin1_rollback": False}
        window.open_settings(2)
        window.sync_status()
        assert window.lin2_file.isEnabled() and not window.lin1_rollback.isVisible()
        with patch.object(QFileDialog, "getOpenFileName", return_value=("candidate.mva", "")), \
                patch.object(bridge, "send", wraps=bridge.send) as sent:
            window.lin2_file.click()
            sent.assert_called_once_with("prepare_firmware", target="rgb_zones_cbtn_smooth", path="candidate.mva")
        until(lambda: not window.firmware_busy)
        assert window.firmware_dialog.windowTitle() == "Обновить RGB Zones до LIN2"
        window.firmware_dialog.reject()
        window.hardware = {**demo_hardware, "zones_install": False, "lin1_rollback": True}
        window.sync_status()
        assert not window.lin2_file.isEnabled() and window.lin1_rollback.isVisible()
        assert "LIN2" in window.fw_version.text() and "103" in window.fw_version.text()
        with patch.object(bridge, "send", wraps=bridge.send) as sent:
            window.lin1_rollback.click()
            sent.assert_called_once_with("prepare_firmware", target="rgb_zones", path=None)
        until(lambda: not window.firmware_busy)
        assert window.firmware_dialog.windowTitle() == "Вернуть RGB Zones (LIN1)"
        window.firmware_dialog.reject()
        window.hardware = demo_hardware
        window.language_select.setCurrentIndex(window.language_select.findData("en"))
        until(lambda: window.settings["language"] == "en" and window.tabs[0].text() == "Custom Buttons")
        assert routes.currentText() == "USB microphone only" and routes.isEnabled()
        assert window.zone_select.itemText(2) == "RGB + Lower LED" and window.draft == draft
        assert "Connect a compatible FIFINE SC3" in window.transfer.text()
        check_zone_animations(window, frames)
        print("Qt + Rust: presets, effects, animated zones, CUSTOM A–D, clickable mixer, Line In, firmware and live language switching passed")
    finally:
        bridge.stop()
        window.close()


if __name__ == "__main__":
    main()
