"""AWEOS File Manager application.

Browses the real filesystem through the kernel's Filesystem Service. Every
listing, creation, deletion, copy, rename and search is a real OS operation
executed through the CELLKERNEL IPC boundary — no demo data.
"""
from __future__ import annotations

from typing import Dict, List, Optional

from . import App


class FileManagerApp(App):
    app_id = "com.awe.files"
    name = "File Manager"
    icon = "folder"
    category = "system"
    caps = ["cap.storage.mount"]

    def _fs(self):
        return self.kernel.get_service("filesystem")

    def list_dir(self, path: str = "/", include_hidden: bool = False) -> List[dict]:
        return self._fs().list_dir(path, include_hidden)

    def read(self, path: str) -> dict:
        return self._fs().read_file(path)

    def write(self, path: str, text: str, append: bool = False) -> dict:
        return self._fs().write_file(path, text, append)

    def mkdir(self, path: str) -> dict:
        return self._fs().create_dir(path)

    def delete(self, path: str, recursive: bool = False) -> bool:
        return self._fs().delete(path, recursive)

    def rename(self, src: str, dst: str) -> dict:
        return self._fs().rename(src, dst)

    def copy(self, src: str, dst: str) -> dict:
        return self._fs().copy(src, dst)

    def move(self, src: str, dst: str) -> dict:
        return self._fs().move(src, dst)

    def search(self, query: str, root: str = "/") -> List[dict]:
        return self._fs().search(query, root)

    def usage(self, path: str = "/") -> dict:
        return self._fs().usage(path)

    def home(self) -> str:
        return self._fs().root
