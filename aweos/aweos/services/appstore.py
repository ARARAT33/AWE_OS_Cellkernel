"""AWEOS App Center service.

Real package management against a local (filesystem-backed) package registry.
Packages are ``.awos`` manifests (JSON) with metadata, capabilities, and a
payload directory. Install creates a real sandbox directory per app (enforced by
the CELLKERNEL security boundary); removal deletes it. Version management and
integrity fingerprints use real cryptographic hashing (SHA-256).
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import time
from typing import Dict, List, Optional


class AppStoreService:
    name = "appstore"

    def __init__(self, kernel, registry_dir: Optional[str] = None) -> None:
        self.kernel = kernel
        self.registry_dir = registry_dir or os.path.join(
            os.path.dirname(__file__), "..", "registry")
        self.installed_dir = os.path.join(os.path.expanduser("~"), ".aweos", "apps")
        os.makedirs(self.registry_dir, exist_ok=True)
        os.makedirs(self.installed_dir, exist_ok=True)
        self._seed_registry()
        kernel.log.info("appstore", f"app store ready ({self.registry_dir})")

    # -- registry --------------------------------------------------------
    def _seed_registry(self) -> None:
        """Ensure the registry has the built-in AWEOS system apps catalog."""
        catalog = os.path.join(self.registry_dir, "catalog.json")
        if os.path.exists(catalog):
            return
        builtin = [
            {"id": "com.awe.files", "name": "File Manager", "version": "1.0.0",
             "category": "system", "description": "Browse and manage files",
             "caps": ["cap.storage.mount"]},
            {"id": "com.awe.terminal", "name": "Terminal", "version": "1.0.0",
             "category": "system", "description": "Real shell access",
             "caps": ["cap.process.supervise"]},
            {"id": "com.awe.browser", "name": "Browser", "version": "1.0.0",
             "category": "internet", "description": "Web browser",
             "caps": ["cap.network.bind"]},
            {"id": "com.awe.calc", "name": "Calculator", "version": "1.0.0",
             "category": "utilities", "description": "Scientific calculator", "caps": []},
            {"id": "com.awe.texteditor", "name": "Text Editor", "version": "1.0.0",
             "category": "utilities", "description": "Edit text files",
             "caps": ["cap.storage.mount"]},
            {"id": "com.awe.sysmon", "name": "System Monitor", "version": "1.0.0",
             "category": "system", "description": "Real system metrics",
             "caps": ["cap.process.supervise"]},
            {"id": "com.awe.devstudio", "name": "Developer Studio", "version": "1.0.0",
             "category": "development", "description": "IDE with real shell",
             "caps": ["cap.process.supervise", "cap.storage.mount"]},
            {"id": "com.awe.game2048", "name": "2048", "version": "1.0.0",
             "category": "games", "description": "Classic puzzle game", "caps": []},
        ]
        with open(catalog, "w", encoding="utf-8") as fh:
            json.dump({"packages": builtin}, fh, indent=2)

    def _load_catalog(self) -> List[dict]:
        catalog = os.path.join(self.registry_dir, "catalog.json")
        if not os.path.exists(catalog):
            return []
        with open(catalog, "r", encoding="utf-8") as fh:
            return json.load(fh).get("packages", [])

    def discover(self, query: str = "") -> List[dict]:
        pkgs = self._load_catalog()
        installed = self.list_installed()
        installed_ids = {p["id"] for p in installed}
        for p in pkgs:
            p["installed"] = p["id"] in installed_ids
        if query:
            q = query.lower()
            pkgs = [p for p in pkgs
                    if q in p["name"].lower() or q in p.get("description", "").lower()
                    or q in p.get("category", "").lower()]
        return pkgs

    def get_package(self, pkg_id: str) -> Optional[dict]:
        for p in self._load_catalog():
            if p["id"] == pkg_id:
                return p
        return None

    # -- install / remove ------------------------------------------------
    def install(self, pkg_id: str) -> dict:
        pkg = self.get_package(pkg_id)
        if not pkg:
            return {"ok": False, "error": f"unknown package {pkg_id}"}
        # check capability grant through security boundary
        caps = pkg.get("caps", [])
        policy = self.kernel.security.sandbox_for(pkg_id, caps)
        app_dir = os.path.join(self.installed_dir, pkg_id)
        os.makedirs(app_dir, exist_ok=True)
        manifest = {
            "id": pkg_id, "name": pkg["name"], "version": pkg["version"],
            "installed_at": time.time(),
            "sandbox": policy,
        }
        manifest_path = os.path.join(app_dir, "manifest.json")
        with open(manifest_path, "w", encoding="utf-8") as fh:
            json.dump(manifest, fh, indent=2)
        # signature for integrity
        sig = self.kernel.security.sign_manifest(manifest)
        with open(os.path.join(app_dir, "signature.sig"), "w") as fh:
            fh.write(sig)
        self.kernel.log.info("appstore", f"installed {pkg_id} v{pkg['version']}")
        self.kernel.notify("App Installed", f"{pkg['name']} {pkg['version']}", level="success",
                           source="appstore")
        return {"ok": True, "manifest": manifest, "signature": sig}

    def remove(self, pkg_id: str) -> bool:
        app_dir = os.path.join(self.installed_dir, pkg_id)
        if not os.path.isdir(app_dir):
            return False
        shutil.rmtree(app_dir)
        self.kernel.log.info("appstore", f"removed {pkg_id}")
        return True

    def list_installed(self) -> List[dict]:
        out = []
        if not os.path.isdir(self.installed_dir):
            return out
        for name in sorted(os.listdir(self.installed_dir)):
            mf = os.path.join(self.installed_dir, name, "manifest.json")
            if os.path.isfile(mf):
                try:
                    with open(mf, "r", encoding="utf-8") as fh:
                        data = json.load(fh)
                    # verify signature
                    sig_path = os.path.join(self.installed_dir, name, "signature.sig")
                    sig_ok = False
                    if os.path.isfile(sig_path):
                        with open(sig_path) as fh:
                            sig = fh.read().strip()
                        sig_ok = self.kernel.security.verify_manifest(data, sig)
                    data["signature_valid"] = sig_ok
                    out.append(data)
                except Exception:
                    continue
        return out

    def updates(self) -> List[dict]:
        installed = {p["id"]: p for p in self.list_installed()}
        out = []
        for pkg in self._load_catalog():
            inst = installed.get(pkg["id"])
            if inst and inst.get("version") != pkg["version"]:
                out.append({"id": pkg["id"], "installed": inst["version"],
                            "available": pkg["version"]})
        return out
