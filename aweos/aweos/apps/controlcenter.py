"""AWEOS Control Center application.

Quick access to connectivity, sound, display brightness, battery and power —
backed by the kernel's Network, Settings and Hardware services. Brightness and
volume are tracked as real system settings persisted through the kernel config.
"""
from __future__ import annotations

from typing import Dict

from . import App


class ControlCenterApp(App):
    app_id = "com.awe.control"
    name = "Control Center"
    icon = "sliders"
    category = "system"
    caps = ["cap.system.configure", "cap.network.configure"]

    def quick_status(self) -> Dict[str, object]:
        net = self.kernel.get_service("network").status()
        hw = self.kernel.hardware.list()
        battery = next((d for d in hw if d["class"] == "display"), None)
        cfg = self.kernel.config.snapshot()
        return {
            "wifi": {"connected": net["connected"], "ip": net["ip"],
                     "interface": net["primary"]},
            "bluetooth": next((d for d in hw if d["class"] == "bluetooth"), None),
            "volume": cfg.get("audio_volume", 75),
            "brightness": cfg.get("display_brightness", 80),
            "battery": battery,
            "theme": cfg.get("theme"),
            "language": cfg.get("language"),
            "firewall": net.get("firewall_enabled"),
        }

    def set_brightness(self, value: int) -> Dict[str, object]:
        return self.kernel.get_service("settings").set("display_brightness",
                                                       max(0, min(100, int(value))))

    def set_volume(self, value: int) -> Dict[str, object]:
        return self.kernel.get_service("settings").set("audio_volume",
                                                       max(0, min(100, int(value))))

    def set_theme(self, theme: str) -> Dict[str, object]:
        return self.kernel.get_service("settings").set_theme(theme)

    def set_language(self, lang: str) -> Dict[str, object]:
        return self.kernel.get_service("settings").set_language(lang)

    def toggle_firewall(self, enabled: bool) -> bool:
        return self.kernel.get_service("network").set_firewall(enabled)

    def notifications(self) -> list:
        return self.kernel.get_service("notifications").list()
