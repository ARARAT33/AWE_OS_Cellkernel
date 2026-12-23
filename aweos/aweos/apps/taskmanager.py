"""AWEOS Task Manager application.

Displays real running processes and their real resource usage via the kernel's
Process Manager. Supports graceful and forced termination with capability
enforcement (``cap.process.kill``).
"""
from __future__ import annotations

from typing import Dict, List, Optional

from . import App


class TaskManagerApp(App):
    app_id = "com.awe.taskmgr"
    name = "Task Manager"
    icon = "activity"
    category = "system"
    caps = ["cap.process.supervise", "cap.process.kill"]

    def list_processes(self) -> List[dict]:
        return self.kernel.process.list()

    def process_detail(self, pid: int) -> Dict[str, object]:
        p = self.kernel.process.get(pid)
        if not p:
            return {"error": "not found"}
        p["usage"] = self.kernel.process.usage(pid)
        return p

    def kill(self, pid: int, force: bool = False) -> bool:
        if not self.kernel.security.check("cap.process.kill", subject=self.app_id):
            raise PermissionError("cap.process.kill required")
        return self.kernel.process.kill(pid, force)

    def system_metrics(self) -> Dict[str, object]:
        snap = self.kernel.process.host_snapshot()
        mem = self.kernel.memory.stats()
        return {"host": snap, "memory": mem}

    def host_processes(self) -> List[dict]:
        """Real host process list via psutil (read-only)."""
        try:
            import psutil
            out = []
            for p in psutil.process_iter(["pid", "name", "username", "cpu_percent",
                                          "memory_percent", "status"]):
                try:
                    info = p.info
                    out.append({"pid": info["pid"], "name": info["name"],
                                "user": info["username"],
                                "cpu_percent": info["cpu_percent"],
                                "mem_percent": round(info["memory_percent"] or 0, 1),
                                "status": info["status"]})
                except Exception:
                    continue
            out.sort(key=lambda x: x["cpu_percent"] or 0, reverse=True)
            return out
        except Exception:
            return []
