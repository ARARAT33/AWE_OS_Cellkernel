"""AWEOS internationalization.

A translation architecture with an extensible locale-file backend. Every
user-facing string in the OS is resolved through :class:`Translator`; no
user-facing text is hardcoded in application source. Right-to-left languages
(Arabic, Hebrew, Persian, Urdu) are flagged so the layout engine can flip.
"""
from __future__ import annotations

import json
import os
import threading
from typing import Dict, List, Optional

LOCALE_DIR = os.path.join(os.path.dirname(__file__), "locales")

# Languages the OS ships locale files for.
SUPPORTED = ["en", "hy", "ru", "fr", "de", "es", "ar", "zh", "ja", "ko", "pt", "it", "hi"]

# Languages laid out right-to-left.
RTL = {"ar", "fa", "he", "ur"}

# Canonical English key set (the source of truth for translations).
KEYS = [
    "os.name", "os.tagline",
    "menu.applications", "menu.power", "menu.lock", "menu.settings", "menu.logout",
    "launcher.placeholder", "launcher.open",
    "dock.files", "dock.terminal", "dock.settings", "dock.browser",
    "taskbar.search", "taskbar.wifi", "taskbar.battery", "taskbar.volume",
    "notif.center", "notif.empty", "notif.clear",
    "wm.close", "wm.minimize", "wm.maximize", "wm.restore", "wm.fullscreen",
    "app.files", "app.terminal", "app.settings", "app.browser", "app.taskmgr",
    "app.sysmon", "app.control", "app.security", "app.devstudio", "app.store",
    "app.calc", "app.editor", "app.recovery",
    "files.title", "files.newfolder", "files.newfile", "files.delete", "files.copy",
    "files.paste", "files.rename", "files.search", "files.up", "files.home",
    "term.title", "term.prompt",
    "set.display", "set.sound", "set.network", "set.bluetooth", "set.keyboard",
    "set.mouse", "set.storage", "set.privacy", "set.security", "set.accounts",
    "set.apps", "set.notifications", "set.updates", "set.accessibility",
    "set.personalization", "set.power", "set.developer", "set.about",
    "set.theme", "set.accent", "set.language", "set.scale", "set.wallpaper",
    "set.light", "set.dark", "set.auto",
    "net.status", "net.connected", "net.disconnected", "net.dns", "net.adapter",
    "sec.title", "sec.status", "sec.firewall", "sec.audit", "sec.caps", "sec.identity",
    "mon.cpu", "mon.memory", "mon.storage", "mon.network", "mon.processes",
    "mon.uptime", "mon.kernel", "mon.services", "mon.temps",
    "task.pid", "task.name", "task.cpu", "task.mem", "task.kill", "task.user",
    "store.title", "store.discover", "store.install", "store.remove", "store.installed",
    "dev.title", "dev.editor", "dev.explorer", "dev.run", "dev.terminal", "dev.git",
    "ctrl.wifi", "ctrl.bt", "ctrl.sound", "ctrl.brightness", "ctrl.battery", "ctrl.power",
    "calc.title", "editor.title", "recovery.title",
    "common.cancel", "common.ok", "common.apply", "common.close", "common.save", "common.open",
    "power.shutdown", "power.reboot", "power.sleep", "power.lock",
    "boot.phase", "kernel.state", "kernel.ready",
]
