"""AWEOS Window Manager (AYUI).

Real window management state: creation, positioning, sizing, focus, z-order,
minimize/maximize/restore, snapping, virtual desktops, multi-window tracking.
Window state is authoritative in the kernel; the desktop renders whatever state
the window manager holds, so keyboard shortcuts and app-driven window operations
are fully functional.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from typing import Dict, List, Optional


@dataclass
class Window:
    id: int
    app_id: str
    title: str
    x: int = 60
    y: int = 60
    width: int = 880
    height: int = 560
    z: int = 0
    minimized: bool = False
    maximized: bool = False
    fullscreen: bool = False
    focused: bool = False
    desktop: int = 0
    created_at: float = field(default_factory=time.time)
    prev_bounds: Optional[dict] = None

    def to_dict(self) -> dict:
        return {"id": self.id, "app_id": self.app_id, "title": self.title,
                "x": self.x, "y": self.y, "width": self.width, "height": self.height,
                "z": self.z, "minimized": self.minimized, "maximized": self.maximized,
                "fullscreen": self.fullscreen, "focused": self.focused,
                "desktop": self.desktop, "created_at": self.created_at}


class WindowManager:
    name = "windowmanager"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self._lock = threading.RLock()
        self._windows: Dict[int, Window] = {}
        self._seq = 0
        self._zseq = 0
        self.current_desktop = 0
        self.desktop_count = 4
        kernel.log.info("windowmanager", "window manager initialized")

    # -- window lifecycle ------------------------------------------------
    def create_window(self, app_id: str, title: str, x: int = 60, y: int = 60,
                      width: int = 880, height: int = 560) -> Window:
        with self._lock:
            self._seq += 1
            self._zseq += 1
            w = Window(self._seq, app_id, title, x, y, width, height,
                       z=self._zseq, desktop=self.current_desktop, focused=True)
            for other in self._windows.values():
                other.focused = False
            self._windows[w.id] = w
        self.kernel.events.publish("window.created", w.to_dict(), topic="ui", source="wm")
        self.kernel.log.info("wm", f"window created: {w.id} '{title}' ({app_id})")
        return w

    def close_window(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.pop(wid, None)
        if not w:
            return False
        self.kernel.events.publish("window.closed", {"id": wid}, topic="ui", source="wm")
        # focus topmost remaining
        with self._lock:
            remaining = sorted(self._windows.values(),
                               key=lambda x: x.z, reverse=True)
            if remaining:
                remaining[0].focused = True
        return True

    def focus(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            for other in self._windows.values():
                other.focused = False
            self._zseq += 1
            w.z = self._zseq
            w.focused = True
        self.kernel.events.publish("window.focused", {"id": wid}, topic="ui", source="wm")
        return True

    def move(self, wid: int, x: int, y: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.x, w.y = x, y
        return True

    def resize(self, wid: int, width: int, height: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.width, w.height = max(240, width), max(160, height)
        return True

    def minimize(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.minimized = True
            w.focused = False
        return True

    def maximize(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            if not w.maximized:
                w.prev_bounds = {"x": w.x, "y": w.y, "width": w.width, "height": w.height}
            w.maximized = not w.maximized
            if w.maximized:
                w.x, w.y, w.width, w.height = 0, 28, 10000, 10000
            elif w.prev_bounds:
                b = w.prev_bounds
                w.x, w.y, w.width, w.height = b["x"], b["y"], b["width"], b["height"]
        return True

    def restore(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.minimized = False
            w.fullscreen = False
            if w.maximized and w.prev_bounds:
                b = w.prev_bounds
                w.x, w.y, w.width, w.height = b["x"], b["y"], b["width"], b["height"]
                w.maximized = False
        return self.focus(wid)

    def toggle_fullscreen(self, wid: int) -> bool:
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.fullscreen = not w.fullscreen
        return True

    def snap(self, wid: int, side: str) -> bool:
        """Snap window to left/right half or top (maximize) of the workspace."""
        with self._lock:
            w = self._windows.get(wid)
            if not w:
                return False
            w.maximized = False
            if side == "left":
                w.x, w.y, w.width, w.height = 0, 28, 640, 692
            elif side == "right":
                w.x, w.y, w.width, w.height = 648, 28, 640, 692
            elif side == "top":
                w.maximized = True
                w.prev_bounds = {"x": w.x, "y": w.y, "width": w.width, "height": w.height}
                w.x, w.y, w.width, w.height = 0, 28, 10000, 10000
        return True

    # -- virtual desktops ------------------------------------------------
    def switch_desktop(self, index: int) -> bool:
        if not (0 <= index < self.desktop_count):
            return False
        with self._lock:
            self.current_desktop = index
        self.kernel.events.publish("desktop.switched", {"desktop": index}, topic="ui", source="wm")
        return True

    def windows_on(self, desktop: Optional[int] = None) -> List[dict]:
        d = self.current_desktop if desktop is None else desktop
        with self._lock:
            return [w.to_dict() for w in sorted(self._windows.values(), key=lambda x: x.z)
                    if w.desktop == d]

    def all_windows(self) -> List[dict]:
        with self._lock:
            return [w.to_dict() for w in sorted(self._windows.values(), key=lambda x: x.z)]

    def focused_window(self) -> Optional[dict]:
        with self._lock:
            for w in self._windows.values():
                if w.focused:
                    return w.to_dict()
        return None

    # -- keyboard shortcuts dispatch ------------------------------------
    def handle_shortcut(self, key: str) -> Optional[dict]:
        """Process a global keyboard shortcut; returns the action taken."""
        fw = self.focused_window()
        if key == "alt+f4" and fw:
            self.close_window(fw["id"])
            return {"action": "close", "id": fw["id"]}
        if key == "alt+tab":
            with self._lock:
                wins = sorted(self._windows.values(), key=lambda x: x.z, reverse=True)
            if wins:
                self.focus(wins[-1].id)
                return {"action": "focus_next", "id": wins[-1].id}
        if key == "super+left" and fw:
            self.snap(fw["id"], "left")
            return {"action": "snap_left", "id": fw["id"]}
        if key == "super+right" and fw:
            self.snap(fw["id"], "right")
            return {"action": "snap_right", "id": fw["id"]}
        if key == "super+up" and fw:
            self.maximize(fw["id"])
            return {"action": "maximize", "id": fw["id"]}
        if key == "super+down" and fw:
            self.minimize(fw["id"])
            return {"action": "minimize", "id": fw["id"]}
        if key.startswith("ctrl+alt+"):
            suffix = key.split("+")[-1]
            if suffix.isdigit() and 0 <= int(suffix) < self.desktop_count:
                self.switch_desktop(int(suffix))
                return {"action": "switch_desktop", "desktop": int(suffix)}
        return None
