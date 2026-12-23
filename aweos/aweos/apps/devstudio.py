"""AWEOS Developer Studio application.

An integrated development environment with a real file explorer, code editor,
terminal integration, and build/run tools — all operating through the kernel's
Filesystem and Terminal services on the real host.
"""
from __future__ import annotations

import os
from typing import Dict, List, Optional

from . import App


class DeveloperStudioApp(App):
    app_id = "com.awe.devstudio"
    name = "Developer Studio"
    icon = "code"
    category = "development"
    caps = ["cap.process.supervise", "cap.storage.mount"]

    def _fs(self):
        return self.kernel.get_service("filesystem")

    def _term(self):
        return self.kernel.get_service("terminal")

    # -- file explorer ---------------------------------------------------
    def list_project(self, path: str) -> List[dict]:
        return self._fs().list_dir(path, include_hidden=True)

    def open_file(self, path: str) -> dict:
        return self._fs().read_file(path)

    def save_file(self, path: str, text: str) -> dict:
        return self._fs().write_file(path, text)

    # -- build / run -----------------------------------------------------
    def run(self, cmd: str, cwd: Optional[str] = None) -> dict:
        return self._term().run_command(cmd, cwd, timeout=60.0)

    def build(self, project_path: str, build_cmd: str = "make") -> dict:
        return self.run(build_cmd, cwd=project_path)

    # -- git integration (real host git) ---------------------------------
    def git_status(self, repo_path: str) -> dict:
        return self.run("git status --porcelain", cwd=repo_path)

    def git_log(self, repo_path: str, count: int = 10) -> dict:
        return self.run(f"git log --oneline -n {count}", cwd=repo_path)

    def git_diff(self, repo_path: str) -> dict:
        return self.run("git diff", cwd=repo_path)

    # -- templates -------------------------------------------------------
    def templates(self) -> List[dict]:
        return [
            {"id": "python-app", "name": "Python AWEOS App",
             "description": "AWEOS application skeleton in Python"},
            {"id": "rust-crate", "name": "Rust Kernel Module",
             "description": "no_std kernel module skeleton"},
            {"id": "service", "name": "System Service",
             "description": "CELLKERNEL system service skeleton"},
        ]

    def apply_template(self, template_id: str, target_dir: str) -> dict:
        os.makedirs(target_dir, exist_ok=True)
        if template_id == "python-app":
            main = os.path.join(target_dir, "main.py")
            with open(main, "w") as fh:
                fh.write('"""AWEOS application entry point."""\n'
                         'from aweos.apps import App\n\n'
                         'class MyApp(App):\n'
                         '    app_id = "com.example.myapp"\n'
                         '    name = "My App"\n')
            return {"ok": True, "created": [main]}
        return {"ok": False, "error": f"unknown template {template_id}"}
