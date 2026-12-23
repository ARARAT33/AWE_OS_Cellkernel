"""AWEOS application framework.

Every AWEOS application subclasses :class:`App`. The framework wires the app
to the CELLKERNEL through the app's registered IPC services and capability
policy, handles lifecycle (launch, pause, resume, close), and exposes
notifications and settings through the kernel — never through private channels.
"""
from __future__ import annotations

from typing import Any, Dict, List, Optional


class App:
    """Base class for all AWEOS applications."""

    app_id: str = "com.awe.app"
    name: str = "App"
    icon: str = "app"
    category: str = "system"
    version: str = "1.0.0"
    caps: List[str] = []

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self.state = "created"
        self._window_id: Optional[int] = None

    # -- lifecycle -------------------------------------------------------
    def on_launch(self) -> dict:
        self.state = "running"
        self.kernel.log.info(f"app:{self.app_id}", f"{self.name} launched")
        return {"ok": True}

    def on_close(self) -> None:
        self.state = "closed"
        self.kernel.log.info(f"app:{self.app_id}", f"{self.name} closed")

    def on_pause(self) -> None:
        self.state = "paused"

    def on_resume(self) -> None:
        self.state = "running"

    # -- window helpers --------------------------------------------------
    def open_window(self, title: Optional[str] = None, **bounds) -> int:
        w = self.kernel.get_service("windowmanager").create_window(
            self.app_id, title or self.name, **bounds)
        self._window_id = w.id
        return w.id

    def close_window(self) -> None:
        if self._window_id is not None:
            self.kernel.get_service("windowmanager").close_window(self._window_id)
            self._window_id = None

    # -- kernel helpers --------------------------------------------------
    def notify(self, title: str, body: str, level: str = "info") -> None:
        self.kernel.notify(title, body, level, source=self.app_id)

    def require(self, cap: str) -> None:
        self.kernel.security.require(cap, subject=self.app_id)

    def ipc(self, service: str, method: str, params: Optional[dict] = None) -> Any:
        return self.kernel.ipc.request(service, method, params or {})
