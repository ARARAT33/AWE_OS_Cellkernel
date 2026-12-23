"""CELLKERNEL logging and diagnostics.

A ring-buffered logger that both prints to stdout and retains the last N
records so the System Monitor and Security Center can display real kernel
diagnostics. Severity levels follow syslog conventions.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from typing import List, Optional

LEVELS = ["TRACE", "DEBUG", "INFO", "WARN", "ERROR", "FATAL"]
_LEVEL_WEIGHT = {l: i for i, l in enumerate(LEVELS)}


@dataclass
class LogRecord:
    level: str
    component: str
    message: str
    timestamp: float = field(default_factory=time.time)
    pid: Optional[int] = None

    def to_dict(self) -> dict:
        return {
            "level": self.level,
            "component": self.component,
            "message": self.message,
            "timestamp": self.timestamp,
            "pid": self.pid,
        }


class KernelLogger:
    def __init__(self, capacity: int = 2000, min_level: str = "DEBUG") -> None:
        self._lock = threading.RLock()
        self._records: List[LogRecord] = []
        self._capacity = capacity
        self._min_level = min_level
        self._handlers: List[callable] = []

    def add_handler(self, h: callable) -> None:
        with self._lock:
            self._handlers.append(h)

    def _emit(self, level: str, component: str, message: str, pid: Optional[int] = None) -> None:
        if _LEVEL_WEIGHT.get(level, 1) < _LEVEL_WEIGHT.get(self._min_level, 1):
            return
        rec = LogRecord(level, component, message, pid=pid)
        with self._lock:
            self._records.append(rec)
            if len(self._records) > self._capacity:
                self._records = self._records[-self._capacity:]
            handlers = list(self._handlers)
        for h in handlers:
            try:
                h(rec)
            except Exception:
                pass
        try:
            ts = time.strftime("%H:%M:%S", time.localtime(rec.timestamp))
            print(f"[{ts}][{level}][{component}] {message}")
        except Exception:
            pass

    def trace(self, c, m, pid=None): self._emit("TRACE", c, m, pid)
    def debug(self, c, m, pid=None): self._emit("DEBUG", c, m, pid)
    def info(self, c, m, pid=None): self._emit("INFO", c, m, pid)
    def warn(self, c, m, pid=None): self._emit("WARN", c, m, pid)
    def error(self, c, m, pid=None): self._emit("ERROR", c, m, pid)
    def fatal(self, c, m, pid=None): self._emit("FATAL", c, m, pid)

    def recent(self, limit: int = 200, level: Optional[str] = None) -> List[LogRecord]:
        with self._lock:
            items = list(reversed(self._records))
        if level:
            items = [r for r in items if r.level == level]
        return items[:limit]

    def clear(self) -> None:
        with self._lock:
            self._records.clear()
