"""CELLKERNEL event system.

A typed, in-process publish/subscribe event bus used by the kernel and every
system service to broadcast and react to system events (boot phases, hardware
changes, process lifecycle, security events, etc.).
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from typing import Callable, Dict, List, Optional


@dataclass
class KernelEvent:
    """A single system event emitted on the kernel event bus."""

    topic: str
    name: str
    data: dict = field(default_factory=dict)
    source: str = "kernel"
    timestamp: float = field(default_factory=time.time)
    seq: int = 0

    def to_dict(self) -> dict:
        return {
            "topic": self.topic,
            "name": self.name,
            "data": self.data,
            "source": self.source,
            "timestamp": self.timestamp,
            "seq": self.seq,
        }


class EventBus:
    """Thread-safe publish/subscribe event bus."""

    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._handlers: Dict[str, List[Callable[[KernelEvent], None]]] = {}
        self._any: List[Callable[[KernelEvent], None]] = []
        self._history: List[KernelEvent] = []
        self._seq = 0
        self._max_history = 1000

    def subscribe(self, name: str, handler: Callable[[KernelEvent], None]) -> Callable[[], None]:
        """Subscribe to events named ``name``. Returns an unsubscribe callable."""
        with self._lock:
            self._handlers.setdefault(name, []).append(handler)

        def unsub() -> None:
            with self._lock:
                lst = self._handlers.get(name)
                if lst and handler in lst:
                    lst.remove(handler)

        return unsub

    def subscribe_all(self, handler: Callable[[KernelEvent], None]) -> None:
        with self._lock:
            self._any.append(handler)

    def publish(self, name: str, data: Optional[dict] = None, *, topic: str = "system",
                source: str = "kernel") -> KernelEvent:
        ev = KernelEvent(topic=topic, name=name, data=data or {}, source=source)
        with self._lock:
            self._seq += 1
            ev.seq = self._seq
            self._history.append(ev)
            if len(self._history) > self._max_history:
                self._history = self._history[-self._max_history:]
            handlers = list(self._handlers.get(name, []))
            any_handlers = list(self._any)
        for h in handlers:
            try:
                h(ev)
            except Exception as exc:  # handlers must never break the bus
                print(f"[eventbus] handler error for {name}: {exc}")
        for h in any_handlers:
            try:
                h(ev)
            except Exception as exc:
                print(f"[eventbus] any-handler error: {exc}")
        return ev

    def recent(self, limit: int = 100, name: Optional[str] = None) -> List[KernelEvent]:
        with self._lock:
            items = list(reversed(self._history))
        if name:
            items = [e for e in items if e.name == name]
        return items[:limit]


# Well-known event names (used across the system).
EVENT_BOOT_PHASE = "kernel.boot.phase"
EVENT_HARDWARE_CHANGED = "hardware.changed"
EVENT_PROCESS_SPAWN = "process.spawn"
EVENT_PROCESS_EXIT = "process.exit"
EVENT_SERVICE_STATE = "service.state"
EVENT_SECURITY = "security.event"
EVENT_CONFIG_CHANGED = "config.changed"
EVENT_NOTIFICATION = "notification"
EVENT_RESOURCE_PRESSURE = "resource.pressure"
EVENT_DRIVER = "driver.lifecycle"
