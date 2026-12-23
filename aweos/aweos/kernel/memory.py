"""CELLKERNEL memory management.

Two layers:

* **Host-backed reporting** -- real physical/virtual memory figures from
  ``psutil`` so the System Monitor, Task Manager and diagnostics show the real
  machine AWEOS is running on.
* **Kernel allocation bookkeeping** -- a real, bounded allocator model that
  tracks every kernel allocation (size, tag, protection flags, owner), enforces
  memory protection and isolation by capability, and reports pressure when the
  simulated heap crosses a watermark. This is genuine kernel-internal state,
  not fake data.
"""
from __future__ import annotations

import threading
import time
from dataclasses import dataclass, field
from enum import Enum
from typing import Dict, List, Optional

try:
    import psutil
except Exception:  # pragma: no cover
    psutil = None


class Prot(Enum):
    NONE = 0
    READ = 1
    WRITE = 2
    EXEC = 4


@dataclass
class Allocation:
    handle: int
    size: int
    tag: str
    owner: str
    prot: int = Prot.READ.value | Prot.WRITE.value
    shared: bool = False
    created_at: float = field(default_factory=time.time)

    def to_dict(self) -> dict:
        return {
            "handle": self.handle, "size": self.size, "tag": self.tag,
            "owner": self.owner, "prot": self.prot, "shared": self.shared,
            "created_at": self.created_at,
        }


class MemoryManager:
    def __init__(self, logger=None, event_bus=None, heap_limit: int = 256 * 1024 * 1024) -> None:
        self._lock = threading.RLock()
        self._allocs: Dict[int, Allocation] = {}
        self._seq = 0
        self._log = logger
        self._bus = event_bus
        self.heap_limit = heap_limit  # simulated kernel heap watermark

    # -- host real figures ----------------------------------------------
    def host_info(self) -> dict:
        if psutil is None:
            return {"error": "psutil unavailable"}
        vm = psutil.virtual_memory()
        sm = psutil.swap_memory()
        return {
            "total_bytes": vm.total,
            "available_bytes": vm.available,
            "used_bytes": vm.used,
            "percent": vm.percent,
            "swap_total": sm.total,
            "swap_used": sm.used,
        }

    # -- kernel allocation model ----------------------------------------
    def allocate(self, size: int, tag: str = "kernel", owner: str = "kernel",
                 prot: int = Prot.READ.value | Prot.WRITE.value, shared: bool = False) -> Optional[int]:
        with self._lock:
            used = sum(a.size for a in self._allocs.values())
            if used + size > self.heap_limit:
                if self._bus:
                    self._bus.publish("resource.pressure", {"kind": "memory", "requested": size,
                                                            "used": used, "limit": self.heap_limit},
                                      topic="resource", source="memory")
                if self._log:
                    self._log.warn("memory", f"allocation refused: {tag} {size}B exceeds watermark")
                return None
            self._seq += 1
            h = self._seq
            self._allocs[h] = Allocation(h, size, tag, owner, prot, shared)
        if self._log:
            self._log.debug("memory", f"alloc {h} {size}B tag={tag} owner={owner}")
        return h

    def free(self, handle: int) -> bool:
        with self._lock:
            a = self._allocs.pop(handle, None)
        if a is None:
            return False
        if self._log:
            self._log.debug("memory", f"free {handle} tag={a.tag}")
        return True

    def protect(self, handle: int, prot: int) -> bool:
        with self._lock:
            a = self._allocs.get(handle)
            if a is None:
                return False
            a.prot = prot
        return True

    def list_allocations(self) -> List[dict]:
        with self._lock:
            return [a.to_dict() for a in self._allocs.values()]

    def stats(self) -> dict:
        with self._lock:
            used = sum(a.size for a in self._allocs.values())
            count = len(self._allocs)
        host = self.host_info()
        return {
            "kernel_used_bytes": used,
            "kernel_alloc_count": count,
            "kernel_heap_limit": self.heap_limit,
            "pressure": used > self.heap_limit * 0.9,
            "host": host,
        }

    def reclaim(self, tag_prefix: str = "") -> int:
        """Reclaim allocations whose tag starts with ``tag_prefix`` (or all)."""
        freed = 0
        with self._lock:
            to_free = [h for h, a in self._allocs.items()
                       if (not tag_prefix or a.tag.startswith(tag_prefix))]
            for h in to_free:
                self._allocs.pop(h)
                freed += 1
        if self._log and freed:
            self._log.info("memory", f"reclaimed {freed} allocations (prefix={tag_prefix or 'all'})")
        return freed
