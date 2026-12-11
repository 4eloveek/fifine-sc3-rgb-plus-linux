from __future__ import annotations

import math
from pathlib import Path

from PySide6.QtCore import QPointF, QRectF, QSize, Qt, Signal
from PySide6.QtGui import (
    QColor, QConicalGradient, QImage, QLinearGradient, QPainter, QPainterPath, QPen, QPolygonF, QTransform,
)
from PySide6.QtWidgets import (
    QAbstractButton, QDialog, QFrame, QHBoxLayout, QLabel, QProgressBar, QPushButton,
    QVBoxLayout, QWidget,
)

from .i18n import localize, localize_detail, tr

ASSETS = Path(__file__).with_name("assets")
ZONE_NAMES = (
    "CUSTOM B", "Change Voice", "RGB + Lower LED", "CUSTOM D",
    "Line Out", "Headphone", "Line In", "Mic", "CUSTOM C", "CUSTOM A",
    "ELECTRIC (Auto-Tune)", "48V",
)
MIXER_ART = QRectF(0, 0, 1209, 875)
# Outlines in sc3_mixer_base.png coordinates, using the confirmed hardware order.
ZONE_OUTLINES = (
    ((944, 426), (1096, 428), (1127, 545), (969, 555)),  # CUSTOM B
    ((912, 277), (1066, 281), (1091, 393), (934, 394)),  # Change Voice
    ((879, 139), (1029, 146), (1058, 243), (899, 248)),  # RGB
    ((977, 555), (1130, 547), (1162, 673), (1006, 683)),  # CUSTOM D
    ((865, 637), (989, 625), (1011, 733), (887, 747)),  # Line Out
    ((728, 645), (849, 636), (875, 741), (752, 755)),  # Headphone
    ((585, 651), (708, 640), (732, 748), (608, 761)),  # Line In
    ((435, 658), (564, 647), (589, 757), (460, 770)),  # Mic
    ((208, 597), (380, 581), (407, 711), (230, 726)),  # CUSTOM C
    ((185, 446), (354, 436), (381, 557), (206, 574)),  # CUSTOM A
    ((149, 278), (326, 271), (350, 388), (169, 400)),  # ELECTRIC
    ((120, 125), (292, 122), (313, 225), (137, 231)),  # 48V
)
LOWER_LED_ZONE = 2
# The original artwork has no lower LED mask. Draw a small shared indicator on the front edge.
LOWER_LED = QRectF(723, 789, 66, 12)
LOWER_LED_HIT = LOWER_LED.adjusted(-19, -14, 19, 14)


def label(text="", style=None, *, wrap=False):
    result = QLabel()
    if text:
        localize(result, "text", text)
    if style:
        result.setObjectName(style)
    result.setWordWrap(wrap)
    return result


def card(name="card"):
    panel = QFrame()
    panel.setObjectName(name)
    return panel


def rule(vertical=False):
    result = QFrame()
    result.setObjectName("rule")
    if vertical:
        result.setFixedWidth(1)
    else:
        result.setFixedHeight(1)
    return result


def button(text, *, name=None, action=None, height=None):
    result = QPushButton()
    if text:
        localize(result, "text", text)
    result.setCursor(Qt.CursorShape.PointingHandCursor)
    if name:
        result.setObjectName(name)
    if action:
        result.clicked.connect(lambda _checked=False: action())
    if height:
        result.setFixedHeight(height)
    return result


def menu_action(menu, text, action=None):
    item = menu.addAction(text)
    localize(item, "text", text)
    if action is not None:
        item.triggered.connect(lambda _checked=False: action())
    return item


class Toggle(QAbstractButton):
    def __init__(self, name):
        super().__init__()
        localize(self, "accessibleName", name)
        localize(self, "toolTip", name)
        self.setCheckable(True)
        self.setFixedSize(48, 25)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setFocusPolicy(Qt.FocusPolicy.StrongFocus)

    def paintEvent(self, event):
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        accent = self.property("accent") or "#ff7800"
        border = QColor(accent if self.hasFocus() or self.isChecked() else "#454545")
        fill = QColor(accent if self.isChecked() else "#282828")
        if not self.isEnabled():
            fill = QColor("#1a1a1a")
            border = QColor("#303030")
        painter.setPen(border)
        painter.setBrush(fill)
        painter.drawRoundedRect(QRectF(1, 2, 46, 21), 11, 11)
        painter.setPen(Qt.PenStyle.NoPen)
        painter.setBrush(QColor("#f2f2f2" if self.isEnabled() else "#666666"))
        painter.drawEllipse(QRectF(28 if self.isChecked() else 5, 5, 15, 15))


class ColorWheel(QWidget):
    changed = Signal(QColor)

    def __init__(self):
        super().__init__()
        self.setMinimumSize(234, 220)
        self.setFocusPolicy(Qt.FocusPolicy.StrongFocus)
        localize(self, "accessibleName", "HSV color wheel")
        localize(self, "toolTip", "Outer ring: hue · Inner disc: saturation and value · Arrow keys: adjust")
        self.hue = 28 / 360
        self.saturation = self.value = 1.0
        self.drag = ""

    def sizeHint(self):
        return QSize(352, 352)

    def set_color(self, color):
        hue, saturation, value, _ = color.getHsvF()
        if hue >= 0:
            self.hue = hue
        self.saturation, self.value = saturation, value
        self.update()

    def geometry_for_wheel(self):
        size = min(self.width(), self.height())
        center = QPointF(self.width() / 2, self.height() / 2)
        thickness = max(29, size * 0.118)
        outer = size / 2 - 7
        return center, outer, thickness, max(1.0, outer - thickness - 12)

    @staticmethod
    def circle(center, radius):
        return QRectF(center.x() - radius, center.y() - radius, radius * 2, radius * 2)

    def paintEvent(self, event):
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        center, outer, thickness, inner = self.geometry_for_wheel()
        hue = QConicalGradient(center, 0)
        for index in range(13):
            hue.setColorAt(index / 12, QColor.fromHsvF((-index / 12) % 1, 1, 1))
        ring = QPainterPath()
        ring.addEllipse(self.circle(center, outer))
        ring.addEllipse(self.circle(center, outer - thickness))
        painter.fillPath(ring, hue)

        rect = self.circle(center, inner)
        extent = inner / math.sqrt(2)
        disc = QPainterPath()
        disc.addEllipse(rect)
        across = QLinearGradient(center.x() - extent, 0, center.x() + extent, 0)
        across.setColorAt(0, QColor("white"))
        across.setColorAt(1, QColor.fromHsvF(self.hue, 1, 1))
        down = QLinearGradient(0, center.y() - extent, 0, center.y() + extent)
        down.setColorAt(0, QColor(0, 0, 0, 0))
        down.setColorAt(1, QColor("black"))
        painter.fillPath(disc, across)
        painter.fillPath(disc, down)
        painter.setBrush(Qt.BrushStyle.NoBrush)
        painter.setPen(QPen(QColor("#555555" if self.hasFocus() else "#292929"), 2))
        painter.drawEllipse(rect)

        angle = self.hue * math.tau
        radius = outer - thickness / 2
        ring_point = center + QPointF(math.cos(angle) * radius, math.sin(angle) * radius)
        disc_point = center + QPointF((2 * self.saturation - 1) * extent, (1 - 2 * self.value) * extent)
        for point, size, fill in (
            (ring_point, 12, QColor.fromHsvF(self.hue, 1, 1)),
            (disc_point, 7, QColor.fromHsvF(self.hue, self.saturation, self.value)),
        ):
            painter.setBrush(fill)
            painter.setPen(QPen(QColor("#272727"), 6))
            painter.drawEllipse(point, size, size)
            painter.setPen(QPen(QColor("white"), 3))
            painter.drawEllipse(point, size, size)

    def mousePressEvent(self, event):
        if event.button() != Qt.MouseButton.LeftButton:
            return
        center, outer, thickness, _ = self.geometry_for_wheel()
        pos = event.position() - center
        if math.hypot(pos.x(), pos.y()) > outer + 4:
            return
        self.drag = "ring" if math.hypot(pos.x(), pos.y()) >= outer - thickness - 8 else "disc"
        self.select(event.position())

    def mouseMoveEvent(self, event):
        if self.drag:
            self.select(event.position())

    def mouseReleaseEvent(self, event):
        self.drag = ""

    def select(self, point):
        center, _, _, inner = self.geometry_for_wheel()
        pos = point - center
        if self.drag == "ring":
            self.hue = (math.atan2(pos.y(), pos.x()) / math.tau) % 1
        else:
            extent = inner / math.sqrt(2)
            self.saturation = max(0.0, min(1.0, (pos.x() / extent + 1) / 2))
            self.value = max(0.0, min(1.0, (1 - pos.y() / extent) / 2))
        self.commit_color()

    def keyPressEvent(self, event):
        step = 0.04 if event.modifiers() & Qt.KeyboardModifier.ShiftModifier else 0.01
        key = event.key()
        if key in (Qt.Key.Key_Left, Qt.Key.Key_Right):
            self.saturation = max(0.0, min(1.0, self.saturation + (step if key == Qt.Key.Key_Right else -step)))
        elif key in (Qt.Key.Key_Up, Qt.Key.Key_Down):
            self.value = max(0.0, min(1.0, self.value + (step if key == Qt.Key.Key_Up else -step)))
        elif key in (Qt.Key.Key_PageUp, Qt.Key.Key_PageDown):
            self.hue = (self.hue + (step if key == Qt.Key.Key_PageUp else -step)) % 1
        else:
            super().keyPressEvent(event)
            return
        self.commit_color()

    def commit_color(self):
        self.changed.emit(QColor.fromHsvF(self.hue, self.saturation, self.value))
        self.update()


class MixerPreview(QWidget):
    zoneClicked = Signal(int)

    def __init__(self):
        super().__init__()
        self.setFixedHeight(164)
        localize(self, "accessibleName", "FIFINE SC3 lighting preview. Click a button to edit its zone.")
        self.setMouseTracking(True)
        self.base, self.glow, self.leds = (
            QImage(str(ASSETS / name)).scaledToWidth(440, Qt.TransformationMode.SmoothTransformation)
            for name in ("sc3_mixer_base.png", "sc3_rgb_glow_mask.png", "sc3_rgb_mask.png")
        )
        self.paths = []
        for outline in ZONE_OUTLINES:
            path = QPainterPath()
            path.addPolygon(QPolygonF([QPointF(x, y) for x, y in outline]))
            path.closeSubpath()
            self.paths.append(path)
        self.tiles = [self.mask_tile(path) for path in self.paths]
        self.zone_colors = [None] * len(ZONE_NAMES)
        self.zone_tints = [None] * len(ZONE_NAMES)
        self.zone_levels = ()
        self.selected_zone = None
        self.hovered_zone = None
        self.sync_tooltip()
        self.color = QColor("#ff7800")
        self.intensity = 1.0
        self.tints = []
        self.set_light(self.color, 100, True)

    def mask_tile(self, path):
        sx = self.base.width() / MIXER_ART.width()
        sy = self.base.height() / MIXER_ART.height()
        bounds = QTransform.fromScale(sx, sy).mapRect(path.boundingRect()).toAlignedRect()
        rect = QRectF(bounds.x() / sx, bounds.y() / sy, bounds.width() / sx, bounds.height() / sy)
        return rect, (self.glow.copy(bounds), self.leds.copy(bounds))

    @staticmethod
    def tinted(color, masks):
        layers = []
        for mask in masks:
            layer = QImage(mask.size(), QImage.Format.Format_ARGB32_Premultiplied)
            layer.fill(color)
            painter = QPainter(layer)
            painter.setCompositionMode(QPainter.CompositionMode.CompositionMode_DestinationIn)
            painter.drawImage(0, 0, mask)
            painter.end()
            layers.append(layer)
        return layers

    def set_light(self, color, brightness, enabled):
        self.selected_zone = None
        self.zone_levels = ()
        self.intensity = brightness / 100 if enabled else 0
        if color != self.color or not self.tints:
            self.color = QColor(color)
            self.tints = self.tinted(color, (self.glow, self.leds))
        self.update()

    def set_zone_lights(self, colors, brightness, enabled, selected):
        self.selected_zone = selected
        self.zone_levels = tuple(level / 100 if enabled else 0 for level in brightness)
        for index, rgb in enumerate(colors):
            color = QColor(*rgb)
            if color != self.zone_colors[index]:
                self.zone_colors[index] = color
                self.zone_tints[index] = self.tinted(color, self.tiles[index][1])
        self.update()

    def set_zone_frame(self, colors):
        # Rust frames already include brightness. Put it in the glow opacity
        # so dim animated LEDs reveal the underlying dark mixer photo.
        hues, levels = [], []
        for rgb in colors:
            peak = max(rgb)
            hues.append([round(channel * 255 / peak) for channel in rgb] if peak else rgb)
            levels.append(peak * 100 / 255)
        self.set_zone_lights(hues, levels, True, None)

    def image_rect(self):
        scale = min(self.width() / MIXER_ART.width(), self.height() / MIXER_ART.height())
        width, height = MIXER_ART.width() * scale, MIXER_ART.height() * scale
        return QRectF((self.width() - width) / 2, (self.height() - height) / 2, width, height)

    def zone_at(self, position):
        rect = self.image_rect()
        if rect.isEmpty() or not rect.contains(position):
            return None
        point = QPointF((position.x() - rect.x()) * MIXER_ART.width() / rect.width(),
                        (position.y() - rect.y()) * MIXER_ART.height() / rect.height())
        if LOWER_LED_HIT.contains(point):
            return LOWER_LED_ZONE
        return next((index for index, path in enumerate(self.paths) if path.contains(point)), None)

    def hover_zone(self, index):
        if self.hovered_zone == index:
            return
        self.hovered_zone = index
        if index is None:
            self.unsetCursor()
        else:
            self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.sync_tooltip()
        self.update()

    def sync_tooltip(self):
        self.setToolTip(tr("Click a button to edit its RGB zone") if self.hovered_zone is None
                        else tr("Edit {zone}", zone=tr(ZONE_NAMES[self.hovered_zone])))

    def mouseMoveEvent(self, event):
        self.hover_zone(self.zone_at(event.position()))

    def leaveEvent(self, event):
        self.hover_zone(None)
        super().leaveEvent(event)

    def mousePressEvent(self, event):
        if event.button() == Qt.MouseButton.LeftButton and (index := self.zone_at(event.position())) is not None:
            self.zoneClicked.emit(index)
            event.accept()
        else:
            super().mousePressEvent(event)

    @staticmethod
    def draw_tints(painter, rect, layers, intensity):
        for layer, opacity in zip(layers, (0.22, 1.0)):
            painter.setOpacity(intensity * opacity)
            painter.drawImage(rect, layer)

    def draw_zones(self, painter):
        for index, intensity in enumerate(self.zone_levels):
            if intensity:
                painter.save()
                painter.setClipPath(self.paths[index])
                self.draw_tints(painter, self.tiles[index][0], self.zone_tints[index], intensity)
                painter.restore()
        painter.setPen(Qt.PenStyle.NoPen)
        painter.setBrush(QColor("#292929"))
        painter.drawRoundedRect(LOWER_LED, 5, 5)
        painter.setOpacity(self.zone_levels[LOWER_LED_ZONE])
        painter.setBrush(self.zone_colors[LOWER_LED_ZONE])
        painter.drawRoundedRect(LOWER_LED, 5, 5)

    def draw_outline(self, painter, index, selected):
        color = QColor("#ffffff" if selected else "#b8b8b8")
        pen = QPen(color)
        pen.setWidthF(1.4 if selected else 1.0)
        pen.setCosmetic(True)
        pen.setJoinStyle(Qt.PenJoinStyle.RoundJoin)
        painter.setPen(pen)
        painter.setBrush(Qt.BrushStyle.NoBrush)
        painter.drawPath(self.paths[index])
        if index == LOWER_LED_ZONE and self.selected_zone is not None:
            painter.drawRoundedRect(LOWER_LED.adjusted(-5, -5, 5, 5), 7, 7)

    def paintEvent(self, event):
        painter = QPainter(self)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform)
        rect = self.image_rect()
        painter.translate(rect.x(), rect.y())
        painter.scale(rect.width() / MIXER_ART.width(), rect.height() / MIXER_ART.height())
        painter.drawImage(MIXER_ART, self.base)
        if self.zone_levels:
            self.draw_zones(painter)
        else:
            self.draw_tints(painter, MIXER_ART, self.tints, self.intensity)
        painter.setOpacity(1.0)
        if self.hovered_zone is not None and self.hovered_zone != self.selected_zone:
            self.draw_outline(painter, self.hovered_zone, False)
        if self.selected_zone is not None:
            self.draw_outline(painter, self.selected_zone, True)


class ZoneTestDialog(QDialog):
    identify = Signal(int)
    compare = Signal()

    def __init__(self, parent, count):
        super().__init__(parent)
        localize(self, "windowTitle", "Identify RGB Zones")
        self.setMinimumWidth(460)
        self.last = count - 1
        self.index = 0
        self.showing_palette = False
        layout = QVBoxLayout(self)
        layout.setContentsMargins(25, 24, 25, 22)
        layout.setSpacing(13)
        layout.addWidget(label("Identify RGB Zones", "heading"))
        layout.addWidget(label("Note which button or light turns green at each step. "
                               "The mixer can still show its own status lights.", "secondary", wrap=True))
        self.position = label("Waiting for the SC3…", "section")
        layout.addWidget(self.position)
        self.problem = label("", "secondary", wrap=True)
        self.problem.setTextFormat(Qt.TextFormat.PlainText)
        self.problem.hide()
        layout.addWidget(self.problem)
        row = QHBoxLayout()
        self.previous = button("Previous", action=lambda: self.select(self.index - 1))
        self.next = button("Next", action=lambda: self.select(self.index + 1))
        self.palette = button("Show 12 Colors", action=self.toggle_palette)
        for control in (self.previous, self.next, self.palette):
            control.setEnabled(False)
            row.addWidget(control)
        row.addStretch(1)
        row.addWidget(button("Close", action=self.reject))
        layout.addLayout(row)

    def select(self, index):
        self.problem.hide()
        self.identify.emit(index)

    def toggle_palette(self):
        if self.showing_palette:
            self.select(self.index)
        else:
            self.problem.hide()
            self.compare.emit()

    def sync(self, active):
        if active is None:
            return
        self.showing_palette = active["mode"] == "palette"
        if self.showing_palette:
            localize(self.position, "text", "{count} colors at once", count=self.last + 1)
        else:
            self.index = active["index"]
            localize(self.position, "text", "Zone {index} (0–{last}) · {zone}",
                     index=self.index, last=self.last, zone=tr(ZONE_NAMES[self.index]))
        self.previous.setEnabled(self.index > 0)
        self.next.setEnabled(self.index < self.last)
        localize(self.palette, "text", "Show One Zone" if self.showing_palette else "Show 12 Colors")
        self.palette.setEnabled(True)

    def show_error(self, detail):
        localize_detail(self.problem, "text", detail)
        self.problem.show()


class FirmwareDialog(QDialog):
    def __init__(self, parent, title):
        super().__init__(parent)
        localize(self, "windowTitle", title)
        self.setWindowModality(Qt.WindowModality.WindowModal)
        self.setMinimumWidth(490)
        self.can_close = False
        layout = QVBoxLayout(self)
        layout.setContentsMargins(25, 24, 25, 22)
        layout.setSpacing(15)
        layout.addWidget(label(title, "heading"))
        self.detail = label("Preparing SC3…", "secondary", wrap=True)
        self.detail.setTextFormat(Qt.TextFormat.PlainText)
        layout.addWidget(self.detail)
        self.bar = QProgressBar()
        self.bar.setRange(0, 0)
        layout.addWidget(self.bar)
        self.close_button = button("Close", action=self.reject)
        self.close_button.setEnabled(False)
        layout.addWidget(self.close_button, 0, Qt.AlignmentFlag.AlignRight)

    def progress(self, percent, detail):
        self.bar.setRange(0, 100) if percent else self.bar.setRange(0, 0)
        self.bar.setValue(percent)
        localize_detail(self.detail, "text", detail)

    def finish(self, detail, success):
        self.can_close = True
        localize_detail(self.detail, "text", detail)
        self.bar.setRange(0, 100)
        if success:
            self.bar.setValue(100)
        self.close_button.setEnabled(True)

    def reject(self):
        if self.can_close:
            super().reject()
