"""AWEOS Browser application.

Real networking through the kernel's Network Service: fetches pages over HTTP(S)
with firewall enforcement and DNS resolution. The browser stores real bookmarks
and history in the user's AWEOS app-data directory.
"""
from __future__ import annotations

import json
import os
import time
from typing import Dict, List, Optional

from . import App


class BrowserApp(App):
    app_id = "com.awe.browser"
    name = "Browser"
    icon = "globe"
    category = "internet"
    caps = ["cap.network.bind"]

    def __init__(self, kernel) -> None:
        super().__init__(kernel)
        self.data_dir = os.path.join(os.path.expanduser("~"), ".aweos", "apps", self.app_id)
        os.makedirs(self.data_dir, exist_ok=True)
        self._history: List[dict] = self._load("history.json") or []
        self._bookmarks: List[dict] = self._load("bookmarks.json") or []

    def _load(self, name: str):
        p = os.path.join(self.data_dir, name)
        if os.path.isfile(p):
            with open(p, "r", encoding="utf-8") as fh:
                return json.load(fh)
        return None

    def _save(self, name: str, data) -> None:
        p = os.path.join(self.data_dir, name)
        with open(p, "w", encoding="utf-8") as fh:
            json.dump(data, fh, indent=2, ensure_ascii=False)

    def navigate(self, url: str) -> dict:
        if not url.startswith(("http://", "https://")):
            url = "https://" + url
        net = self.kernel.get_service("network")
        result = net.fetch_url(url)
        entry = {"url": url, "ok": result.get("ok", False),
                 "timestamp": time.time(),
                 "title": url}
        self._history.append(entry)
        if len(self._history) > 500:
            self._history = self._history[-500:]
        self._save("history.json", self._history)
        return result

    def history(self, limit: int = 100) -> List[dict]:
        return list(reversed(self._history))[:limit]

    def add_bookmark(self, url: str, title: str = "") -> dict:
        b = {"url": url, "title": title or url, "created": time.time()}
        self._bookmarks.append(b)
        self._save("bookmarks.json", self._bookmarks)
        return b

    def remove_bookmark(self, url: str) -> bool:
        before = len(self._bookmarks)
        self._bookmarks = [b for b in self._bookmarks if b["url"] != url]
        self._save("bookmarks.json", self._bookmarks)
        return len(self._bookmarks) < before

    def bookmarks(self) -> List[dict]:
        return list(self._bookmarks)

    def resolve(self, hostname: str) -> List[str]:
        return self.kernel.get_service("network").resolve(hostname)
