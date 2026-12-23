"""AWEOS Settings application.

Exposes the full system configuration through the kernel's Settings Service.
Every change is a validated kernel mutation that fires a system-wide event.
"""
from __future__ import annotations

from typing import Any, Dict

from . import App


class SettingsApp(App):
    app_id = "com.awe.settings"
    name = "Settings"
    icon = "gear"
    category = "system"
    caps = ["cap.system.configure"]

    def _svc(self):
        return self.kernel.get_service("settings")

    def snapshot(self) -> Dict[str, Any]:
        return self._svc().snapshot()

    def set(self, key: str, value: Any) -> Dict[str, Any]:
        return self._svc().set(key, value)

    def set_theme(self, theme: str) -> Dict[str, Any]:
        return self._svc().set_theme(theme)

    def set_accent(self, accent: str) -> Dict[str, Any]:
        return self._svc().set_accent(accent)

    def set_language(self, lang: str) -> Dict[str, Any]:
        return self._svc().set_language(lang)

    def set_scale(self, scale: float) -> Dict[str, Any]:
        return self._svc().set_scale(scale)

    def set_wallpaper(self, wallpaper: str) -> Dict[str, Any]:
        return self._svc().set_wallpaper(wallpaper)

    def system_info(self) -> Dict[str, Any]:
        return self._svc().system_info()

    def display_info(self) -> Dict[str, Any]:
        return self.kernel.get_service("display").info()

    def network_status(self) -> Dict[str, Any]:
        return self.kernel.get_service("network").status()

    def storage_usage(self) -> Dict[str, Any]:
        return self.kernel.get_service("filesystem").usage()
