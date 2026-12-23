"""AWEOS System Monitor application.

Real hardware information, kernel version, uptime, CPU, memory, storage, network
and active services — all pulled live from the CELLKERNEL's hardware manager,
process manager, memory manager and service registry.
"""
from __future__ import annotations

from typing import Dict, List

from . import App


class SystemMonitorApp(App):
    app_id = "com.awe.sysmon"
    name = "System Monitor"
    icon = "monitor"
    category = "system"
    caps = ["cap.process.supervise"]

    def overview(self) -> Dict[str, object]:
        k = self.kernel
        return {
            "kernel": k.status(),
            "hardware": k.hardware.list(),
            "memory": k.memory.stats(),
            "processes": k.process.list(),
            "host_metrics": k.process.host_snapshot(),
            "services": k.get_service("servicemanager").list()
                        if k.get_service("servicemanager") else [],
        }

    def hardware(self) -> List[dict]:
        return self.kernel.hardware.list()

    def memory(self) -> Dict[str, object]:
        return self.kernel.memory.stats()

    def cpu(self) -> Dict[str, object]:
        return self.kernel.process.host_snapshot()

    def storage(self) -> List[dict]:
        return [d for d in self.kernel.hardware.list() if d["class"] == "storage"]

    def network(self) -> List[dict]:
        return [d for d in self.kernel.hardware.list() if d["class"] == "net"]

    def services(self) -> List[dict]:
        sm = self.kernel.get_service("servicemanager")
        return sm.list() if sm else []

    def kernel_events(self, limit: int = 50) -> List[dict]:
        return [e.to_dict() for e in self.kernel.events.recent(limit)]

    def kernel_log(self, limit: int = 100) -> List[dict]:
        return [r.to_dict() for r in self.kernel.log.recent(limit)]
