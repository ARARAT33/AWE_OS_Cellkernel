"""AWEOS Settings Service.

Bridges the CELLKERNEL configuration store to system-wide integration:
changing theme, accent, language, scale, wallpaper or any other setting is a
validated kernel-config mutation that fires a ``config.changed`` event, which
every UI surface and service listens to. This is how "changing themes updates
all compatible system interfaces" is real rather than simulated.
"""
from __future__ import annotations

from typing import Any, Dict, List, Optional

from ..kernel.sysconfig import DEFAULT_ACCENTS, LANGUAGES, THEMES
from ..i18n.translate import translator


class SettingsService:
    name = "settings"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        kernel.config.on_change(self._on_config_change)
        kernel.log.info("settings", "settings service started")

    def _on_config_change(self, key: str, value: Any) -> None:
        if key == "language":
            translator().set_language(str(value))
        self.kernel.events.publish("config.changed", {"key": key, "value": value},
                                   topic="config", source="settings")

    def snapshot(self) -> Dict[str, Any]:
        snap = self.kernel.config.snapshot()
        snap["available_themes"] = THEMES
        snap["available_accents"] = DEFAULT_ACCENTS
        snap["available_languages"] = LANGUAGES
        return snap

    def set(self, key: str, value: Any) -> Dict[str, Any]:
        errors = self.kernel.config.set(key, value)
        if errors:
            raise ValueError("; ".join(errors))
        self.kernel.log.info("settings", f"config changed: {key}={value!r}")
        return self.kernel.config.snapshot()

    def set_theme(self, theme: str) -> Dict[str, Any]:
        return self.set("theme", theme)

    def set_accent(self, accent: str) -> Dict[str, Any]:
        return self.set("accent", accent)

    def set_language(self, lang: str) -> Dict[str, Any]:
        return self.set("language", lang)

    def set_scale(self, scale: float) -> Dict[str, Any]:
        return self.set("interface_scale", scale)

    def set_wallpaper(self, wallpaper: str) -> Dict[str, Any]:
        return self.set("wallpaper", wallpaper)

    def system_info(self) -> Dict[str, Any]:
        import platform
        import sys
        hw = self.kernel.hardware.list()
        return {
            "os_name": "AWEOS",
            "kernel_version": "CELLKERNEL 0.1.0",
            "kernel_state": self.kernel.state.value,
            "uptime": self.kernel.uptime(),
            "hostname": self.kernel.config.get("hostname"),
            "platform": platform.platform(),
            "python": sys.version.split()[0],
            "device_count": len(hw),
            "arch": platform.machine(),
        }
