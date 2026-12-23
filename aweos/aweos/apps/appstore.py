"""AWEOS App Center application.

Wraps the kernel's App Store Service for the desktop UI.
"""
from __future__ import annotations

from typing import Dict, List

from . import App


class AppStoreApp(App):
    app_id = "com.awe.store"
    name = "App Center"
    icon = "package"
    category = "system"
    caps = ["cap.app.install"]

    def _store(self):
        return self.kernel.get_service("appstore")

    def discover(self, query: str = "") -> List[dict]:
        return self._store().discover(query)

    def install(self, pkg_id: str) -> dict:
        return self._store().install(pkg_id)

    def remove(self, pkg_id: str) -> bool:
        return self._store().remove(pkg_id)

    def list_installed(self) -> List[dict]:
        return self._store().list_installed()

    def updates(self) -> List[dict]:
        return self._store().updates()
