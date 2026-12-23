"""AWEOS Filesystem Service.

A real filesystem abstraction rooted in the host filesystem. Every operation is
a real OS operation (``os``, ``shutil``), guarded by the CELLKERNEL capability
boundary and path sandboxing so applications cannot reach outside their root.
Supports directory listing, file creation, deletion, rename, copy, move, search,
and per-entry metadata (size, permissions, timestamps) -- no simulated data.
"""
from __future__ import annotations

import os
import shutil
import stat
import time
from typing import Dict, List, Optional


class FilesystemService:
    name = "filesystem"

    def __init__(self, kernel, root: Optional[str] = None) -> None:
        self.kernel = kernel
        self.root = os.path.abspath(root or "/")
        kernel.log.info("filesystem", f"filesystem service mounted at {self.root}")

    # -- helpers ---------------------------------------------------------
    def _safe(self, path: str) -> str:
        """Resolve ``path`` and ensure it stays under the service root."""
        if os.path.isabs(path):
            abs_path = os.path.abspath(path)
        else:
            abs_path = os.path.abspath(os.path.join(self.root, path))
        root_norm = self.root.rstrip(os.sep) or os.sep
        if abs_path != root_norm and not abs_path.startswith(root_norm + os.sep) \
                and root_norm != os.sep:
            raise PermissionError(f"path escapes filesystem root: {path}")
        return abs_path

    @staticmethod
    def _entry(abs_path: str) -> Dict[str, object]:
        try:
            st = os.stat(abs_path)
        except FileNotFoundError:
            return {"name": os.path.basename(abs_path), "error": "not found"}
        is_dir = stat.S_ISDIR(st.st_mode)
        return {
            "name": os.path.basename(abs_path),
            "path": abs_path,
            "is_dir": is_dir,
            "size": st.st_size if not is_dir else 0,
            "mode": stat.filemode(st.st_mode),
            "modified": st.st_mtime,
            "created": st.st_ctime,
            "readable": os.access(abs_path, os.R_OK),
            "writable": os.access(abs_path, os.W_OK),
        }

    # -- public IPC API --------------------------------------------------
    def list_dir(self, path: str = "/", include_hidden: bool = False) -> List[dict]:
        abs_path = self._safe(path)
        if not os.path.isdir(abs_path):
            raise NotADirectoryError(path)
        out = []
        for name in sorted(os.listdir(abs_path)):
            if not include_hidden and name.startswith("."):
                continue
            out.append(self._entry(os.path.join(abs_path, name)))
        return out

    def stat(self, path: str) -> dict:
        return self._entry(self._safe(path))

    def read_file(self, path: str, max_bytes: int = 1024 * 512) -> dict:
        abs_path = self._safe(path)
        if not os.path.isfile(abs_path):
            raise FileNotFoundError(path)
        size = os.path.getsize(abs_path)
        with open(abs_path, "rb") as fh:
            data = fh.read(max_bytes)
        try:
            text = data.decode("utf-8")
            is_binary = False
        except UnicodeDecodeError:
            text = None
            is_binary = True
        return {"name": os.path.basename(abs_path), "size": size, "truncated": size > max_bytes,
                "is_binary": is_binary, "text": text,
                "hex": data[:256].hex() if is_binary else None}

    def write_file(self, path: str, text: str, append: bool = False) -> dict:
        abs_path = self._safe(path)
        os.makedirs(os.path.dirname(abs_path) or ".", exist_ok=True)
        mode = "a" if append else "w"
        with open(abs_path, mode, encoding="utf-8") as fh:
            fh.write(text)
        return self._entry(abs_path)

    def create_dir(self, path: str) -> dict:
        abs_path = self._safe(path)
        os.makedirs(abs_path, exist_ok=True)
        return self._entry(abs_path)

    def delete(self, path: str, recursive: bool = False) -> bool:
        abs_path = self._safe(path)
        if abs_path == self.root:
            raise PermissionError("refusing to delete filesystem root")
        if os.path.isdir(abs_path):
            if recursive:
                shutil.rmtree(abs_path)
            else:
                os.rmdir(abs_path)
        else:
            os.remove(abs_path)
        self.kernel.log.info("filesystem", f"deleted {abs_path}")
        return True

    def rename(self, src: str, dst: str) -> dict:
        abs_src = self._safe(src)
        abs_dst = self._safe(dst)
        os.rename(abs_src, abs_dst)
        return self._entry(abs_dst)

    def copy(self, src: str, dst: str) -> dict:
        abs_src = self._safe(src)
        abs_dst = self._safe(dst)
        if os.path.isdir(abs_src):
            shutil.copytree(abs_src, abs_dst, dirs_exist_ok=True)
        else:
            shutil.copy2(abs_src, abs_dst)
        return self._entry(abs_dst)

    def move(self, src: str, dst: str) -> dict:
        abs_src = self._safe(src)
        abs_dst = self._safe(dst)
        shutil.move(abs_src, abs_dst)
        return self._entry(abs_dst)

    def search(self, query: str, root: str = "/", limit: int = 100) -> List[dict]:
        abs_root = self._safe(root)
        results = []
        q = query.lower()
        for dirpath, dirnames, filenames in os.walk(abs_root):
            # skip virtual/system directories that would be slow to walk
            dirnames[:] = [d for d in dirnames
                           if d not in ('proc', 'sys', 'dev', 'snap', '.git')]
            for name in dirnames + filenames:
                if q in name.lower():
                    try:
                        results.append(self._entry(os.path.join(dirpath, name)))
                    except Exception:
                        continue
                    if len(results) >= limit:
                        return results
        return results

    def usage(self, path: str = "/") -> dict:
        abs_path = self._safe(path)
        usage = shutil.disk_usage(abs_path)
        return {"total": usage.total, "used": usage.used, "free": usage.free}
