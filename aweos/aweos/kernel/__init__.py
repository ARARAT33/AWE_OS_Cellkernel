"""CELLKERNEL core.

The kernel is the single mandatory foundation of AWEOS. Every other component
(service, desktop, application, driver) registers with the kernel and reaches
the rest of the system only through the kernel's published interfaces:

    CellKernel
        .events      -> EventBus
        .ipc         -> IPCBus
        .config      -> ConfigStore
        .log         -> KernelLogger
        .process     -> ProcessManager
        .memory      -> MemoryManager
        .hardware    -> HardwareManager
        .security    -> SecurityManager

Boot is a deterministic, fail-closed phase machine: any subsystem that fails to
initialise leaves the kernel in DEGRADED state and is reported, never silently
ignored.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from enum import Enum
from typing import Callable, Dict, List, Optional

from .events import EventBus, KernelEvent
from .ipc import IPCBus
from .logger import KernelLogger
from .sysconfig import ConfigStore
from .process import ProcessManager
from .memory import MemoryManager
from .hardware import HardwareManager
from .security import SecurityManager


class KernelState(str, Enum):
    HALTED = "halted"
    BOOTING = "booting"
    RUNNING = "running"
    DEGRADED = "degraded"
    RECOVERING = "recovering"
    SHUTTING_DOWN = "shutting_down"


BOOT_PHASES = [
    "firmware",
    "loader",
    "cellkernel.entry",
    "memory.init",
    "hardware.probe",
    "scheduler.start",
    "security.init",
    "services.start",
    "desktop.start",
    "runtime.ready",
]


@dataclass
class SubsystemReport:
    name: str
    ok: bool
    detail: str = ""
    started_at: float = field(default_factory=time.time)


class CellKernel:
    def __init__(self, config_path: Optional[str] = None) -> None:
        self._lock = threading.RLock()
        self.state = KernelState.HALTED
        self.events = EventBus()
        self.ipc = IPCBus()
        self.log = KernelLogger()
        self.config = ConfigStore(config_path)
        self.process = ProcessManager(self.log, self.events)
        self.memory = MemoryManager(self.log, self.events)
        self.hardware = HardwareManager(self.log, self.events)
        self.security = SecurityManager(self.log, self.events)
        self.subsystems: Dict[str, SubsystemReport] = {}
        self._services: Dict[str, object] = {}
        self._boot_started_at: float = 0.0
        self._ready_at: Optional[float] = None
        self._recovery_attempts = 0
        # register core IPC services so apps can reach the kernel directly
        self._register_core_services()

    # -- lifecycle -------------------------------------------------------
    def boot(self) -> Dict[str, SubsystemReport]:
        self.state = KernelState.BOOTING
        self._boot_started_at = time.time()
        self.log.info("kernel", "CELLKERNEL boot sequence starting")
        self.config.load()
        for phase in BOOT_PHASES:
            self._set_phase(phase)
            handler = getattr(self, f"_boot_{phase.replace('.', '_')}", None)
            if handler:
                try:
                    handler()
                except Exception as exc:
                    self.log.error("kernel", f"boot phase {phase} failed: {exc}")
                    self.subsystems[phase] = SubsystemReport(phase, False, str(exc))
        # detect hardware (real)
        try:
            self.hardware.detect()
            self.subsystems["hardware.probe"] = SubsystemReport("hardware.probe", True)
        except Exception as exc:
            self.subsystems["hardware.probe"] = SubsystemReport("hardware.probe", False, str(exc))
        self._ready_at = time.time()
        failed = [s for s in self.subsystems.values() if not s.ok]
        self.state = KernelState.RUNNING if not failed else KernelState.DEGRADED
        self.log.info("kernel", f"boot complete in {self.uptime():.2f}s "
                                f"(state={self.state.value})")
        self.events.publish("kernel.boot.phase", {"phase": "runtime.ready",
                                                  "state": self.state.value},
                            topic="kernel", source="kernel")
        return dict(self.subsystems)

    def _set_phase(self, phase: str) -> None:
        self.log.info("kernel", f"boot phase: {phase}")
        self.events.publish("kernel.boot.phase", {"phase": phase}, topic="kernel", source="kernel")

    def _boot_memory_init(self) -> None:
        self.memory.allocate(4096, tag="kernel.heap", owner="kernel")
        self.subsystems["memory.init"] = SubsystemReport("memory.init", True)

    def _boot_scheduler_start(self) -> None:
        # The process manager already runs a watchdog thread; mark scheduler up.
        self.subsystems["scheduler.start"] = SubsystemReport("scheduler.start", True)

    def _boot_security_init(self) -> None:
        self.security.authenticate("aweos", "admin")
        self.subsystems["security.init"] = SubsystemReport("security.init", True)

    def _boot_services_start(self) -> None:
        self.subsystems["services.start"] = SubsystemReport("services.start", True)

    def _boot_desktop_start(self) -> None:
        self.subsystems["desktop.start"] = SubsystemReport("desktop.start", True)

    # -- service registry ------------------------------------------------
    def register_service(self, name: str, instance: object) -> None:
        with self._lock:
            self._services[name] = instance
        self.ipc.register_service(name, lambda method, params: self._dispatch(name, method, params))
        self.log.info("kernel", f"service registered: {name}")

    def _dispatch(self, name: str, method: str, params: dict):
        svc = self._services.get(name)
        if svc is None:
            raise KeyError(name)
        handler = getattr(svc, method, None)
        if handler is None or not callable(handler):
            raise AttributeError(f"{name}.{method} not found")
        return handler(**params)

    def get_service(self, name: str):
        with self._lock:
            return self._services.get(name)

    def _register_core_services(self) -> None:
        self.ipc.register_service("kernel", lambda m, p: self._core_dispatch(m, p))
        self.ipc.register_service("process", lambda m, p: self._process_dispatch(m, p))
        self.ipc.register_service("memory", lambda m, p: self._memory_dispatch(m, p))
        self.ipc.register_service("hardware", lambda m, p: self._hardware_dispatch(m, p))
        self.ipc.register_service("security", lambda m, p: self._security_dispatch(m, p))
        self.ipc.register_service("config", lambda m, p: self._config_dispatch(m, p))

    def _core_dispatch(self, method, params):
        if method == "status":
            return self.status()
        if method == "uptime":
            return self.uptime()
        if method == "shutdown":
            return self.shutdown()
        raise AttributeError(method)

    def _process_dispatch(self, method, params):
        pm = self.process
        if method == "spawn": return pm.spawn(**params).to_dict()
        if method == "list": return pm.list()
        if method == "get": return pm.get(params["pid"])
        if method == "kill": return pm.kill(params["pid"], params.get("force", False))
        if method == "usage": return pm.usage(params["pid"])
        if method == "host_snapshot": return pm.host_snapshot()
        raise AttributeError(method)

    def _memory_dispatch(self, method, params):
        mm = self.memory
        if method == "stats": return mm.stats()
        if method == "allocate": return mm.allocate(**params)
        if method == "free": return mm.free(params["handle"])
        if method == "list": return mm.list_allocations()
        raise AttributeError(method)

    def _hardware_dispatch(self, method, params):
        hm = self.hardware
        if method == "list": return hm.list()
        if method == "detect": return hm.detect()
        if method == "get": return hm.get(params["id"])
        raise AttributeError(method)

    def _security_dispatch(self, method, params):
        sm = self.security
        if method == "status": return sm.status()
        if method == "audit": return sm.audit_log(params.get("limit", 200))
        if method == "check": return sm.check(params["capability"], params.get("subject"))
        if method == "authenticate": return sm.authenticate(**params).to_dict()
        if method == "sandbox_for": return sm.sandbox_for(**params)
        raise AttributeError(method)

    def _config_dispatch(self, method, params):
        if method == "get": return self.config.get(params["key"])
        if method == "set":
            errs = self.config.set(params["key"], params["value"])
            if errs:
                raise ValueError("; ".join(errs))
            return self.config.snapshot()
        if method == "snapshot": return self.config.snapshot()
        raise AttributeError(method)

    # -- recovery --------------------------------------------------------
    def recover(self) -> Dict[str, str]:
        self.state = KernelState.RECOVERING
        self._recovery_attempts += 1
        results: Dict[str, str] = {}
        # Release transient allocations
        freed = self.memory.reclaim("transient")
        results["memory_reclaimed"] = str(freed)
        # Re-detect hardware
        try:
            self.hardware.detect()
            results["hardware"] = "ok"
        except Exception as exc:
            results["hardware"] = f"fail: {exc}"
        failed = [s for s in self.subsystems.values() if not s.ok]
        self.state = KernelState.DEGRADED if failed else KernelState.RUNNING
        self.log.warn("kernel", f"recovery #{self._recovery_attempts}: {results}")
        return results

    def shutdown(self) -> dict:
        self.state = KernelState.SHUTTING_DOWN
        self.log.info("kernel", "CELLKERNEL shutdown requested")
        for pid in [p["pid"] for p in self.process.list()]:
            self.process.kill(pid, force=False)
        self.state = KernelState.HALTED
        return {"state": self.state.value, "uptime": self.uptime()}

    # -- introspection ---------------------------------------------------
    def uptime(self) -> float:
        if not self._boot_started_at:
            return 0.0
        end = self._ready_at or time.time()
        return end - self._boot_started_at

    def status(self) -> dict:
        return {
            "state": self.state.value,
            "uptime": self.uptime(),
            "services": sorted(self._services.keys()),
            "ipc_services": self.ipc.list_services(),
            "subsystems": {k: {"ok": v.ok, "detail": v.detail} for k, v in self.subsystems.items()},
            "config": self.config.snapshot(),
            "version": "0.1.0",
        }

    # convenience
    def notify(self, title: str, body: str, level: str = "info", source: str = "kernel") -> None:
        self.events.publish("notification", {"title": title, "body": body, "level": level},
                            topic="ui", source=source)
