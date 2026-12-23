"""CELLKERNEL configuration and validation.

The kernel configuration is a single versioned document. It is loaded from and
persisted to JSON, validated on load and on every mutation, and changes are
broadcast on the event bus so the desktop, settings app and services stay in
sync (changing the theme updates the whole UI, etc.).
"""
from __future__ import annotations

import json
import os
import threading
from dataclasses import asdict, dataclass, field
from typing import Any, Dict, List, Optional

DEFAULT_ACCENTS = ["awe-violet", "awe-cyan", "awe-emerald", "awe-amber", "awe-rose", "awe-blue"]
THEMES = ["light", "dark", "auto"]
LANGUAGES = ["en", "hy", "ru", "fr", "de", "es", "ar", "zh", "ja", "ko", "pt", "it", "hi"]

# Bounds used by validation. These keep the runtime stable on limited hardware.
CONFIG_SCHEMA = {
    "language": {"type": str, "allowed": LANGUAGES},
    "theme": {"type": str, "allowed": THEMES},
    "accent": {"type": str, "allowed": DEFAULT_ACCENTS},
    "interface_scale": {"type": (int, float), "min": 0.75, "max": 2.0},
    "wallpaper": {"type": str},
    "reduce_motion": {"type": bool},
    "hostname": {"type": str, "min_len": 1, "max_len": 63},
    "timezone": {"type": str, "max_len": 64},
    "boot_verbose": {"type": bool},
    "developer_mode": {"type": bool},
    "auto_updates": {"type": bool},
    "firewall_enabled": {"type": bool},
    "network_dns": {"type": str, "max_len": 128},
}


@dataclass
class KernelConfig:
    language: str = "en"
    theme: str = "dark"
    accent: str = "awe-violet"
    interface_scale: float = 1.0
    wallpaper: str = "aurora"
    reduce_motion: bool = False
    hostname: str = "aweos"
    timezone: str = "UTC"
    boot_verbose: bool = False
    developer_mode: bool = False
    auto_updates: bool = True
    firewall_enabled: bool = True
    network_dns: str = "1.1.1.1"
    _version: int = 1

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "KernelConfig":
        known = {k: v for k, v in data.items() if k in cls.__dataclass_fields__}
        return cls(**known)

    def validate(self) -> List[str]:
        errors: List[str] = []
        for key, spec in CONFIG_SCHEMA.items():
            val = getattr(self, key, None)
            if val is None:
                errors.append(f"missing config key: {key}")
                continue
            if not isinstance(val, spec["type"]):
                errors.append(f"{key}: expected {spec['type'].__name__}, got {type(val).__name__}")
                continue
            if "allowed" in spec and val not in spec["allowed"]:
                errors.append(f"{key}: {val!r} not in allowed set")
            if "min" in spec and val < spec["min"]:
                errors.append(f"{key}: {val} < min {spec['min']}")
            if "max" in spec and val > spec["max"]:
                errors.append(f"{key}: {val} > max {spec['max']}")
            if "min_len" in spec and len(str(val)) < spec["min_len"]:
                errors.append(f"{key}: too short")
            if "max_len" in spec and len(str(val)) > spec["max_len"]:
                errors.append(f"{key}: too long")
        return errors


class ConfigStore:
    """Holds the active configuration and persists it atomically."""

    def __init__(self, path: Optional[str] = None) -> None:
        self._lock = threading.RLock()
        self.path = path or os.path.join(os.path.expanduser("~"), ".aweos", "config.json")
        self.config = KernelConfig()
        self._on_change: List[callable] = []

    def load(self) -> List[str]:
        errors: List[str] = []
        try:
            if os.path.exists(self.path):
                with open(self.path, "r", encoding="utf-8") as fh:
                    data = json.load(fh)
                self.config = KernelConfig.from_dict(data)
                errors = self.config.validate()
        except Exception as exc:
            errors.append(f"load failed: {exc}")
        return errors

    def save(self) -> bool:
        try:
            os.makedirs(os.path.dirname(self.path), exist_ok=True)
            tmp = self.path + ".tmp"
            with open(tmp, "w", encoding="utf-8") as fh:
                json.dump(self.config.to_dict(), fh, indent=2)
            os.replace(tmp, self.path)
            return True
        except Exception as exc:
            print(f"[config] save failed: {exc}")
            return False

    def set(self, key: str, value: Any) -> List[str]:
        with self._lock:
            if key not in KernelConfig.__dataclass_fields__:
                return [f"unknown config key: {key}"]
            old = getattr(self.config, key)
            setattr(self.config, key, value)
            errors = self.config.validate()
            if errors:
                setattr(self.config, key, old)  # rollback
                return errors
            self.save()
        for cb in self._on_change:
            try:
                cb(key, value)
            except Exception as exc:
                print(f"[config] change handler error: {exc}")
        return []

    def get(self, key: str, default=None):
        return getattr(self.config, key, default)

    def on_change(self, cb: callable) -> None:
        self._on_change.append(cb)

    def snapshot(self) -> Dict[str, Any]:
        return self.config.to_dict()
