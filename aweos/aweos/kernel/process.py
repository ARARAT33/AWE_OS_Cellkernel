"""CELLKERNEL process management.

Provides a real process manager that supervises OS-level processes via
``subprocess`` and ``psutil``. Each spawned process is tracked with its real
PID, resource usage, priority, capability set and lifecycle state. Built-in
supervision restarts supervised services that exit unexpectedly, enforcing the
kernel's "service supervision" and "background processes" requirements.
"""
from __future__ import annotations

import os
import signal
import threading
import time
import uuid
from dataclasses import dataclass, field
from enum import Enum
from typing import Dict, List, Optional

try:
    import psutil
except Exception:  # pragma: no cover - psutil is a hard dependency at runtime
    psutil = None


class ProcessState(str, Enum):
    STARTING = "starting"
    RUNNING = "running"
    STOPPED = "stopped"
    CRASHED = "crashed"
    SUPERVISED = "supervised"


@dataclass
class Process:
    pid: int
    name: str
    pid_host: Optional[int] = None
    cmd: List[str] = field(default_factory=list)
    caps: List[str] = field(default_factory=list)
    priority: int = 0
    supervised: bool = False
    restart_count: int = 0
    state: ProcessState = ProcessState.STARTING
    started_at: float = field(default_factory=time.time)
    user: str = "aweos"
    environ: Dict[str, str] = field(default_factory=dict)
    _proc = None  # subprocess.Popen

    def to_dict(self) -> dict:
        return {
            "pid": self.pid,
            "host_pid": self.pid_host,
            "name": self.name,
            "cmd": self.cmd,
            "caps": self.caps,
            "priority": self.priority,
            "supervised": self.supervised,
            "restart_count": self.restart_count,
            "state": self.state.value,
            "started_at": self.started_at,
            "user": self.user,
        }


class ProcessManager:
    def __init__(self, logger=None, event_bus=None) -> None:
        self._lock = threading.RLock()
        self._procs: Dict[int, Process] = {}
        self._seq = 0
        self._log = logger
        self._bus = event_bus
        self._watch = threading.Thread(target=self._watchdog, daemon=True)
        self._watch.start()

    # -- spawning --------------------------------------------------------
    def spawn(self, name: str, cmd: List[str], *, caps: Optional[List[str]] = None,
              supervised: bool = False, priority: int = 0, env: Optional[Dict[str, str]] = None,
              cwd: Optional[str] = None) -> Process:
        import subprocess
        with self._lock:
            self._seq += 1
            pid = self._seq
        environ = dict(os.environ)
        if env:
            environ.update(env)
        try:
            proc = subprocess.Popen(
                cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=environ, cwd=cwd,
                start_new_session=True,
            )
            host_pid = proc.pid
            state = ProcessState.SUPERVISED if supervised else ProcessState.RUNNING
            p = Process(pid=pid, name=name, pid_host=host_pid, cmd=list(cmd),
                        caps=caps or [], priority=priority, supervised=supervised,
                        state=state, environ=env or {})
            p._proc = proc
        except Exception as exc:
            p = Process(pid=pid, name=name, cmd=list(cmd), caps=caps or [],
                        supervised=supervised, state=ProcessState.CRASHED)
            if self._log:
                self._log.error("process", f"spawn {name} failed: {exc}")
        with self._lock:
            self._procs[pid] = p
        if self._bus:
            self._bus.publish("process.spawn", p.to_dict(), source="process", topic="process")
        if self._log:
            self._log.info("process", f"spawned {name} (pid={pid} host={p.pid_host})")
        return p

    # -- supervision -----------------------------------------------------
    def _watchdog(self) -> None:
        while True:
            time.sleep(1.0)
            with self._lock:
                items = list(self._procs.items())
            for pid, p in items:
                if p._proc is None:
                    continue
                rc = p._proc.poll()
                if rc is not None:
                    if p.supervised and p.restart_count < 5:
                        with self._lock:
                            p.restart_count += 1
                            p.state = ProcessState.STARTING
                        self.spawn(p.name, p.cmd, caps=p.caps, supervised=True,
                                   priority=p.priority, env=p.environ or None)
                        if self._log:
                            self._log.warn("process", f"supervised {p.name} exited={rc}; restart #{p.restart_count}")
                        self._remove(pid)
                    else:
                        with self._lock:
                            p.state = ProcessState.STOPPED if rc == 0 else ProcessState.CRASHED
                        if self._bus:
                            self._bus.publish("process.exit", {**p.to_dict(), "rc": rc},
                                              source="process", topic="process")
                        if self._log:
                            self._log.info("process", f"{p.name} exited rc={rc}")

    def _remove(self, pid: int) -> None:
        with self._lock:
            self._procs.pop(pid, None)

    # -- control ---------------------------------------------------------
    def kill(self, pid: int, force: bool = False) -> bool:
        with self._lock:
            p = self._procs.get(pid)
        if not p or p._proc is None:
            return False
        sig = signal.SIGKILL if force else signal.SIGTERM
        try:
            os.kill(p.pid_host, sig)
        except Exception:
            try:
                p._proc.kill()
            except Exception:
                pass
        if self._log:
            self._log.info("process", f"killed {p.name} (pid={pid}) force={force}")
        return True

    def list(self) -> List[dict]:
        with self._lock:
            return [p.to_dict() for p in self._procs.values()]

    def get(self, pid: int) -> Optional[dict]:
        with self._lock:
            p = self._procs.get(pid)
            return p.to_dict() if p else None

    def usage(self, pid: int) -> Optional[dict]:
        with self._lock:
            p = self._procs.get(pid)
            host = p.pid_host if p else None
        if host is None or psutil is None:
            return None
        try:
            pr = psutil.Process(host)
            with pr.oneshot():
                return {
                    "cpu_percent": pr.cpu_percent(interval=0.0),
                    "rss_bytes": pr.memory_info().rss,
                    "threads": pr.num_threads(),
                    "status": pr.status(),
                    "create_time": pr.create_time(),
                }
        except Exception:
            return None

    def host_snapshot(self) -> dict:
        if psutil is None:
            return {"error": "psutil unavailable"}
        return {
            "cpu_percent": psutil.cpu_percent(interval=0.0),
            "per_cpu": psutil.cpu_percent(interval=0.0, percpu=True),
            "memory": psutil.virtual_memory()._asdict(),
            "swap": psutil.swap_memory()._asdict(),
            "loadavg": os.getloadavg() if hasattr(os, "getloadavg") else None,
        }
