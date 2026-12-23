"""AWEOS Display Service.

Tracks real display state: resolution detection where available, theme,
wallpaper, interface scale, brightness. All mutations flow through the kernel
config store so every UI surface reacts consistently.
"""
from __future__ import annotations

from typing import Dict


class DisplayService:
    name = "display"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        kernel.log.info("display", "display service started")

    def info(self) -> Dict[str, object]:
        cfg = self.kernel.config.snapshot()
        hw = [d for d in self.kernel.hardware.list() if d["class"] == "display"]
        return {
            "theme": cfg.get("theme"),
            "accent": cfg.get("accent"),
            "wallpaper": cfg.get("wallpaper"),
            "scale": cfg.get("interface_scale"),
            "brightness": cfg.get("display_brightness", 80),
            "displays": hw,
            "reduce_motion": cfg.get("reduce_motion"),
        }

    def set_theme(self, theme: str) -> Dict[str, object]:
        return self.kernel.get_service("settings").set_theme(theme)

    def set_wallpaper(self, wallpaper: str) -> Dict[str, object]:
        return self.kernel.get_service("settings").set_wallpaper(wallpaper)

    def set_scale(self, scale: float) -> Dict[str, object]:
        return self.kernel.get_service("settings").set_scale(scale)

    def set_brightness(self, value: int) -> Dict[str, object]:
        return self.kernel.get_service("settings").set("display_brightness",
                                                       max(0, min(100, int(value))))
