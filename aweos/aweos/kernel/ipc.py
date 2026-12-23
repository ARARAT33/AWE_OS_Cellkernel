"""CELLKERNEL inter-process communication.

Provides two real, in-process communication primitives used by every system
service and application:

* :class:`Channel` -- a named pub/sub topic with buffered history.
* :class:`IPCBus` -- a registry of channels plus a request/response (RPC)
  dispatcher keyed by service name and method.
"""
from __future__ import annotations

import threading
import time
import uuid
from dataclasses import dataclass, field
from typing import Any, Callable, Dict, List, Optional


@dataclass
class Message:
    channel: str
    payload: dict
    sender: str = "kernel"
    timestamp: float = field(default_factory=time.time)
    id: str = field(default_factory=lambda: uuid.uuid4().hex[:12])


class Channel:
    """A named pub/sub channel with bounded history."""

    def __init__(self, name: str, history: int = 64) -> None:
        self.name = name
        self._lock = threading.RLock()
        self._subs: List[Callable[[Message], None]] = []
        self._history: List[Message] = []
        self._max = history

    def publish(self, payload: dict, sender: str = "kernel") -> Message:
        msg = Message(channel=self.name, payload=payload, sender=sender)
        with self._lock:
            self._history.append(msg)
            if len(self._history) > self._max:
                self._history = self._history[-self._max:]
            subs = list(self._subs)
        for s in subs:
            try:
                s(msg)
            except Exception as exc:  # subscriber errors are isolated
                print(f"[ipc:{self.name}] subscriber error: {exc}")
        return msg

    def subscribe(self, handler: Callable[[Message], None]) -> Callable[[], None]:
        with self._lock:
            self._subs.append(handler)

        def unsub() -> None:
            with self._lock:
                if handler in self._subs:
                    self._subs.remove(handler)

        return unsub

    def history(self, limit: int = 64) -> List[Message]:
        with self._lock:
            return list(reversed(self._history))[:limit]


class IPCBus:
    """Registry of channels plus a request/response dispatcher."""

    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._channels: Dict[str, Channel] = {}
        self._services: Dict[str, Callable[[str, dict], Any]] = {}
        self._pending: Dict[str, threading.Event] = {}
        self._responses: Dict[str, Any] = {}

    # --- channels -------------------------------------------------------
    def channel(self, name: str) -> Channel:
        with self._lock:
            ch = self._channels.get(name)
            if ch is None:
                ch = Channel(name)
                self._channels[name] = ch
            return ch

    def publish(self, channel: str, payload: dict, sender: str = "kernel") -> Message:
        return self.channel(channel).publish(payload, sender)

    def subscribe(self, channel: str, handler: Callable[[Message], None]):
        return self.channel(channel).subscribe(handler)

    # --- request / response (RPC) --------------------------------------
    def register_service(self, name: str, handler: Callable[[str, dict], Any]) -> None:
        with self._lock:
            self._services[name] = handler

    def list_services(self) -> List[str]:
        with self._lock:
            return sorted(self._services.keys())

    def request(self, service: str, method: str, params: Optional[dict] = None,
                timeout: float = 10.0) -> Any:
        with self._lock:
            handler = self._services.get(service)
        if handler is None:
            raise KeyError(f"no such IPC service: {service}")
        return handler(method, params or {})
