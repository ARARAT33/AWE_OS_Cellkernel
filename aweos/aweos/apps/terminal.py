"""AWEOS Terminal application.

Wraps the kernel's Terminal Service. Provides interactive PTY-backed shell
sessions plus one-shot command execution. All output is real host shell output
routed through the CELLKERNEL.
"""
from __future__ import annotations

from typing import Dict, List, Optional

from . import App


class TerminalApp(App):
    app_id = "com.awe.terminal"
    name = "Terminal"
    icon = "terminal"
    category = "system"
    caps = ["cap.process.supervise"]

    def _term(self):
        return self.kernel.get_service("terminal")

    def open_session(self, cwd: Optional[str] = None) -> dict:
        return self._term().open_session(cwd)

    def write(self, session_id: int, data: str) -> bool:
        return self._term().write(session_id, data)

    def read(self, session_id: int, since: int = 0) -> dict:
        return self._term().read(session_id, since)

    def close_session(self, session_id: int) -> bool:
        return self._term().close(session_id)

    def list_sessions(self) -> List[dict]:
        return self._term().list_sessions()

    def run(self, cmd: str, cwd: Optional[str] = None, timeout: float = 15.0) -> dict:
        return self._term().run_command(cmd, cwd, timeout)

    def sysinfo(self) -> dict:
        return self.kernel.status()

    def ps(self) -> List[dict]:
        return self.kernel.process.list()
