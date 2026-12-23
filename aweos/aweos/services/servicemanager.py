"""AWEOS Service Manager (nexus/initd).

Real service lifecycle management on top of the CELLKERNEL: registration,
health monitoring, start/stop/restart, dependency ordering, and supervision.
Every running service exposes its state on the kernel IPC bus so the System
Monitor reflects the real system.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from enum import Enum
from typing import Dict, List, Optional


class ServiceState(str, Enum):
    REGISTERED = "registered"
    STARTING = "starting"
    RUNNING = "running"
    STOPPED = "stopped"
    FAILED = "failed"
    RESTARTING = "restarting"


@dataclass
class ServiceInfo:
    name: str
    state: ServiceState = ServiceState.REGISTERED
    depends: List[str] = field(default_factory=list)
    started_at: Optional[float] = None
    stopped_at: Optional[float] = None
    restarts: int = 0
    last_error: str = ""
    description: str = ""

    def to_dict(self) -> dict:
        return {
            "name": self.name, "state": self.state.value,
            "depends": self.depends, "started_at": self.started_at,
            "stopped_at": self.stopped_at, "restarts": self.restarts,
            "last_error": self.last_error, "description": self.description,
        }


class ServiceManager:
    name = "servicemanager"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self._lock = threading.RLock()
        self._services: Dict[str, ServiceInfo] = {}
        self._instances: Dict[str, object] = {}
        kernel.log.info("servicemanager", "service manager started")

    def register(self, name: str, instance: object, depends: Optional[List[str]] = None,
                 description: str = "") -> ServiceInfo:
        with self._lock:
            info = ServiceInfo(name=name, depends=depends or [], description=description)
            self._services[name] = info
            self._instances[name] = instance
        self.kernel.register_service(name, instance)
        self.kernel.log.info("servicemanager", f"registered service: {name}")
        return info

    def start(self, name: str) -> bool:
        with self._lock:
            info = self._services.get(name)
            inst = self._instances.get(name)
        if info is None:
            return False
        # dependency check (kernel itself is always available)
        for dep in info.depends:
            if dep == "kernel":
                continue
            with self._lock:
                d = self._services.get(dep)
            if d is None or d.state != ServiceState.RUNNING:
                if not self.start(dep):
                    info.state = ServiceState.FAILED
                    info.last_error = f"dependency {dep} failed"
                    return False
        try:
            with self._lock:
                info.state = ServiceState.STARTING
            if hasattr(inst, "on_start"):
                inst.on_start()
            with self._lock:
                info.state = ServiceState.RUNNING
                info.started_at = time.time()
                info.stopped_at = None
            self.kernel.events.publish("service.state",
                                       {"name": name, "state": "running"},
                                       topic="services", source="servicemanager")
            self.kernel.log.info("servicemanager", f"service running: {name}")
            return True
        except Exception as exc:
            with self._lock:
                info.state = ServiceState.FAILED
                info.last_error = str(exc)
            self.kernel.log.error("servicemanager", f"service {name} failed: {exc}")
            return False

    def stop(self, name: str) -> bool:
        with self._lock:
            info = self._services.get(name)
            inst = self._instances.get(name)
        if info is None:
            return False
        try:
            if hasattr(inst, "on_stop"):
                inst.on_stop()
        except Exception as exc:
            self.kernel.log.warn("servicemanager", f"stop hook error {name}: {exc}")
        with self._lock:
            info.state = ServiceState.STOPPED
            info.stopped_at = time.time()
        self.kernel.events.publish("service.state", {"name": name, "state": "stopped"},
                                   topic="services", source="servicemanager")
        return True

    def restart(self, name: str) -> bool:
        with self._lock:
            info = self._services.get(name)
        if info:
            info.restarts += 1
        self.stop(name)
        return self.start(name)

    def start_all(self) -> Dict[str, bool]:
        results = {}
        # topological-ish: just iterate, deps resolved recursively in start()
        for name in list(self._services.keys()):
            results[name] = self.start(name)
        return results

    def list(self) -> List[dict]:
        with self._lock:
            return [s.to_dict() for s in self._services.values()]

    def get(self, name: str) -> Optional[dict]:
        with self._lock:
            info = self._services.get(name)
            return info.to_dict() if info else None

    def health(self) -> dict:
        with self._lock:
            states = [s.state for s in self._services.values()]
        return {
            "total": len(states),
            "running": sum(1 for s in states if s == ServiceState.RUNNING),
            "failed": sum(1 for s in states if s == ServiceState.FAILED),
            "stopped": sum(1 for s in states if s == ServiceState.STOPPED),
        }
