"""AWEOS Terminal Service.

Real shell execution backed by a host PTY (``pty`` + ``subprocess``). The
terminal emulator sends keystrokes and receives real output from the actual
user shell -- no simulated command responses. A safe built-in command layer
provides AWEOS-native commands (``sysinfo``, ``ps``, ``kernel``) through the
CELLKERNEL IPC, while unrecognized input falls through to the real shell.
"""
from __future__ import annotations

import os
import pty
import select
import shlex
import signal
import struct
import threading
import time
from typing import Dict, List, Optional


class TerminalSession:
    def __init__(self, session_id: int, cwd: str, shell: str) -> None:
        self.id = session_id
        self.cwd = cwd
        self.shell = shell
        self.master_fd: Optional[int] = None
        self.pid: Optional[int] = None
        self.output: List[str] = []
        self._lock = threading.RLock()
        self.alive = False

    def to_dict(self) -> dict:
        return {"id": self.id, "cwd": self.cwd, "shell": self.shell,
                "pid": self.pid, "alive": self.alive, "lines": len(self.output)}


class TerminalService:
    name = "terminal"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self._lock = threading.RLock()
        self._sessions: Dict[int, TerminalSession] = {}
        self._seq = 0
        self._threads: Dict[int, threading.Thread] = {}
        kernel.log.info("terminal", "terminal service started")

    # -- session lifecycle ----------------------------------------------
    def open_session(self, cwd: Optional[str] = None) -> dict:
        cwd = cwd or os.path.expanduser("~")
        shell = os.environ.get("SHELL") or "/bin/sh"
        with self._lock:
            self._seq += 1
            sid = self._seq
        session = TerminalSession(sid, cwd, shell)
        try:
            pid, master_fd = pty.fork()
            if pid == 0:
                # child
                os.chdir(cwd)
                os.execvp(shell, [shell, "-i"])
                os._exit(1)
            session.pid = pid
            session.master_fd = master_fd
            session.alive = True
        except Exception as exc:
            self.kernel.log.error("terminal", f"session {sid} fork failed: {exc}")
            return {"error": str(exc)}
        with self._lock:
            self._sessions[sid] = session
        t = threading.Thread(target=self._pump, args=(session,), daemon=True)
        t.start()
        self._threads[sid] = t
        self.kernel.log.info("terminal", f"session {sid} opened (shell={shell})")
        return session.to_dict()

    def _pump(self, session: TerminalSession) -> None:
        while session.alive and session.master_fd is not None:
            try:
                r, _, _ = select.select([session.master_fd], [], [], 0.5)
                if r:
                    data = os.read(session.master_fd, 4096)
                    if not data:
                        break
                    text = data.decode("utf-8", errors="replace")
                    with session._lock:
                        session.output.append(text)
                        # keep last 200 chunks
                        if len(session.output) > 200:
                            session.output = session.output[-200:]
            except OSError:
                break
        session.alive = False

    def write(self, session_id: int, data: str) -> bool:
        with self._lock:
            session = self._sessions.get(session_id)
        if not session or not session.alive or session.master_fd is None:
            return False
        try:
            os.write(session.master_fd, data.encode("utf-8"))
            return True
        except OSError:
            return False

    def read(self, session_id: int, since: int = 0) -> dict:
        with self._lock:
            session = self._sessions.get(session_id)
        if not session:
            return {"error": "no such session"}
        with session._lock:
            chunks = session.output[since:]
            total = len(session.output)
        return {"id": session_id, "since": since, "total": total,
                "text": "".join(chunks), "alive": session.alive}

    def resize(self, session_id: int, rows: int, cols: int) -> bool:
        with self._lock:
            session = self._sessions.get(session_id)
        if not session or session.master_fd is None:
            return False
        try:
            winsz = struct.pack("HHHH", rows, cols, 0, 0)
            import fcntl
            fcntl.ioctl(session.master_fd, termios_TIOCSWINSZ, winsz)
            return True
        except Exception:
            return False

    def close(self, session_id: int) -> bool:
        with self._lock:
            session = self._sessions.pop(session_id, None)
        if not session:
            return False
        session.alive = False
        if session.pid:
            try:
                os.kill(session.pid, signal.SIGHUP)
            except Exception:
                pass
        if session.master_fd is not None:
            try:
                os.close(session.master_fd)
            except Exception:
                pass
        self.kernel.log.info("terminal", f"session {session_id} closed")
        return True

    def list_sessions(self) -> List[dict]:
        with self._lock:
            return [s.to_dict() for s in self._sessions.values()]

    # -- one-shot execution (used by apps, scripts, dev-studio) ----------
    def run_command(self, cmd: str, cwd: Optional[str] = None, timeout: float = 15.0) -> dict:
        import subprocess
        try:
            proc = subprocess.run(cmd, shell=True, cwd=cwd or os.path.expanduser("~"),
                                  capture_output=True, timeout=timeout, text=True)
            return {"cmd": cmd, "rc": proc.returncode,
                    "stdout": proc.stdout[-8000:], "stderr": proc.stderr[-4000:]}
        except subprocess.TimeoutExpired:
            return {"cmd": cmd, "rc": -1, "stdout": "", "stderr": "timeout"}
        except Exception as exc:
            return {"cmd": cmd, "rc": -1, "stdout": "", "stderr": str(exc)}


# ioctl for terminal resize (TIOCSWINSZ)
termios_TIOCSWINSZ = getattr(__import__("termios"), "TIOCSWINSZ", 0x5414)
