"""Live translation of Qt controls. English strings are the source catalog."""

import re
from string import Formatter

from PySide6.QtCore import QCoreApplication, QLibraryInfo, QObject, QTranslator

from .translations import BACKEND_FORMATS, RUSSIAN


_language = "en"
_qt_translator = None
_properties = ("text", "toolTip", "accessibleName", "windowTitle")


def set_language(language):
    global _language, _qt_translator
    language = "ru" if language == "ru" else "en"
    if _language == language:
        return False
    _language = language
    app = QCoreApplication.instance()
    if _qt_translator is not None:
        app.removeTranslator(_qt_translator)
        _qt_translator.deleteLater()
        _qt_translator = None
    if language == "ru":
        translator = QTranslator(app)
        if translator.load("qtbase_ru", QLibraryInfo.path(QLibraryInfo.LibraryPath.TranslationsPath)):
            app.installTranslator(translator)
            _qt_translator = translator
        else:
            translator.deleteLater()
    return True


def tr(source, **fields):
    message = RUSSIAN.get(source, source) if _language == "ru" else source
    return message.format(**fields) if fields else message


def _compile(template):
    return re.compile("".join(
        re.escape(literal) + (f"(?P<{field}>.*?)" if field else "")
        for literal, field, _, _ in Formatter().parse(template)
    ))


_backend_rules = [(_compile(source), translated) for source, translated in BACKEND_FORMATS.items()]


def from_backend(source):
    # The backend keeps English diagnostics for its CLI and logs. Translate known
    # messages in the window while preserving paths and raw system error details.
    if _language != "ru":
        return source
    if source in RUSSIAN:
        return RUSSIAN[source]
    if "\n" in source:
        return "\n".join(from_backend(line) for line in source.split("\n"))
    for pattern, template in _backend_rules:
        if match := pattern.fullmatch(source):
            fields = match.groupdict()
            for key in fields.keys() & {"detail", "target", "mode", "section"}:
                fields[key] = from_backend(fields[key])
            return template.format(**fields)
    return source


def _render(binding):
    source, fields, style = binding
    if style == "ui":
        return tr(source, **fields)
    message = from_backend(source)
    return message.replace("\n", " · ") if style == "inline" else message


def _bind(obj, prop, binding):
    obj.setProperty(f"_sc3_l10n_{prop}", binding)
    obj.setProperty(prop, _render(binding))


def localize(obj, prop, source, **fields):
    _bind(obj, prop, [source, fields, "ui"])


def localize_detail(obj, prop, source, *, inline=False):
    _bind(obj, prop, [source, {}, "inline" if inline else "detail"])


def retranslate(root):
    # Only marked properties change. Qt owns their lifetime, and inputs, device
    # state and unfinished edits do not have to be recreated.
    for obj in (root, *root.findChildren(QObject)):
        for prop in _properties:
            if binding := obj.property(f"_sc3_l10n_{prop}"):
                obj.setProperty(prop, _render(binding))
