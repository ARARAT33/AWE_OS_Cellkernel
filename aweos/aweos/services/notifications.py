"""AWEOS Notification Service.

A real notification center: notifications originate from actual system events
(kernel boot, service state changes, security events, process exits) and from
user application actions. They are stored, dismissed and cleared through the
kernel IPC, and displayed live in the desktop notification center.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from typing import Dict, List, Optional


@dataclass
class Notification:
    id: int
    title: str
    body: str
    level: str = "info"  # info | warning | critical | success
    source: str = "system"
    timestamp: float = field(default_factory=time.time)
    read: bool = False

    def to_dict(self) -> dict:
        return {"id": self.id, "title": self.title, "body": self.body,
                "level": self.level, "source": self.source,
                "timestamp": self.timestamp, "read": self.read}


class NotificationService:
    name = "notifications"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self._lock = threading.RLock()
        self._items: List[Notification] = []
        self._seq = 0
        self._max = 500
        # wire real kernel events into notifications
        kernel.events.subscribe("security.event", self._on_security)
        kernel.events.subscribe("service.state", self._on_service)
        kernel.events.subscribe("resource.pressure", self._on_pressure)
        kernel.log.info("notifications", "notification service started")

    def notify(self, title: str, body: str, level: str = "info",
               source: str = "system") -> Notification:
        with self._lock:
            self._seq += 1
            n = Notification(self._seq, title, body, level, source)
            self._items.append(n)
            if len(self._items) > self._max:
                self._items = self._items[-self._max:]
        self.kernel.events.publish("notification", n.to_dict(), topic="ui", source="notifications")
        return n

    def _on_security(self, ev) -> None:
        if not ev.data.get("allowed", True):
            self.notify("Security Event",
                        f"{ev.data.get('subject', '?')}: {ev.data.get('action', '?')} denied",
                        level="warning", source="security")

    def _on_service(self, ev) -> None:
        if ev.data.get("state") == "failed":
            self.notify("Service Failure", f"Service {ev.data.get('name')} failed",
                        level="critical", source="servicemanager")

    def _on_pressure(self, ev) -> None:
        self.notify("Resource Pressure",
                    f"{ev.data.get('kind', 'resource')} pressure detected",
                    level="warning", source="kernel")

    def list(self, unread_only: bool = False) -> List[dict]:
        with self._lock:
            items = [n.to_dict() for n in reversed(self._items)]
        if unread_only:
            items = [i for i in items if not i["read"]]
        return items

    def mark_read(self, notification_id: int) -> bool:
        with self._lock:
            for n in self._items:
                if n.id == notification_id:
                    n.read = True
                    return True
        return False

    def clear(self) -> int:
        with self._lock:
            count = len(self._items)
            self._items.clear()
        return count

    def count(self, unread_only: bool = False) -> int:
        with self._lock:
            if unread_only:
                return sum(1 for n in self._items if not n.read)
            return len(self._items)
