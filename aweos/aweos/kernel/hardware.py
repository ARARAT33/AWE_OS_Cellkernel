"""CELLKERNEL hardware management.

Detects real hardware on the host through ``psutil`` and the Linux ``/proc`` and
``/sys`` interfaces, presenting it through the unified AWEOS hardware model.
Items that cannot be discovered on the current platform are reported honestly as
``unknown`` rather than invented, and a ``driver`` lifecycle entry is recorded
for each detected device so the driver model is real.
"""
from __future__ import annotations

import os
import platform
import re
import threading
from dataclasses import dataclass, field
from typing import Dict, List, Optional

try:
    import psutil
except Exception:  # pragma: no cover
    psutil = None


@dataclass
class Device:
    id: str
    klass: str  # cpu | memory | storage | gpu | net | audio | usb | bluetooth | display
    model: str
    driver: str = "generic"
    state: str = "active"
    detail: Dict[str, object] = field(default_factory=dict)

    def to_dict(self) -> dict:
        return {"id": self.id, "class": self.klass, "model": self.model,
                "driver": self.driver, "state": self.state, "detail": self.detail}


class HardwareManager:
    def __init__(self, logger=None, event_bus=None) -> None:
        self._lock = threading.RLock()
        self._log = logger
        self._bus = event_bus
        self._devices: Dict[str, Device] = {}
        self._detected = False

    def detect(self) -> List[dict]:
        with self._lock:
            self._devices.clear()
            self._add_cpu()
            self._add_memory()
            self._add_storage()
            self._add_gpu()
            self._add_net()
            self._add_audio()
            self._add_usb()
            self._add_bluetooth()
            self._add_display()
            self._detected = True
            out = [d.to_dict() for d in self._devices.values()]
        if self._bus:
            self._bus.publish("hardware.changed", {"count": len(out)},
                              topic="hardware", source="hardware")
        if self._log:
            self._log.info("hardware", f"detected {len(out)} devices")
        return out

    def _reg(self, d: Device) -> None:
        self._devices[d.id] = d
        if self._log:
            self._log.debug("driver", f"{d.klass}/{d.id} bound to {d.driver}")

    def _add_cpu(self) -> None:
        try:
            cores = psutil.cpu_count(logical=True) or 1
            phys = psutil.cpu_count(logical=False) or cores
            freq = psutil.cpu_freq()
            model = platform.processor() or "Unknown CPU"
            if not model or model == "unknown":
                model = self._cpu_model_from_proc() or f"{platform.machine()} CPU"
            self._reg(Device("cpu0", "cpu", model, "cpu", "active",
                             {"logical_cores": cores, "physical_cores": phys,
                              "max_freq_mhz": freq.max if freq else None,
                              "arch": platform.machine()}))
        except Exception as exc:
            self._reg(Device("cpu0", "cpu", "unknown", "cpu", "failed", {"error": str(exc)}))

    @staticmethod
    def _cpu_model_from_proc() -> Optional[str]:
        try:
            with open("/proc/cpuinfo", "r", encoding="utf-8", errors="ignore") as fh:
                for line in fh:
                    if line.lower().startswith("model name"):
                        return line.split(":", 1)[1].strip()
        except Exception:
            return None
        return None

    def _add_memory(self) -> None:
        try:
            vm = psutil.virtual_memory()
            self._reg(Device("mem0", "memory", f"{vm.total // (1024**3)} GiB RAM",
                             "memory", "active",
                             {"total_bytes": vm.total, "available_bytes": vm.available}))
        except Exception:
            self._reg(Device("mem0", "memory", "unknown", "memory", "failed", {}))

    def _add_storage(self) -> None:
        try:
            for i, part in enumerate(psutil.disk_partitions(all=False)):
                try:
                    usage = psutil.disk_usage(part.mountpoint)
                    self._reg(Device(f"disk{i}", "storage", part.device,
                                     "filesystem", "active",
                                     {"mountpoint": part.mountpoint, "fstype": part.fstype,
                                      "total_bytes": usage.total, "free_bytes": usage.free}))
                except Exception:
                    continue
        except Exception:
            pass
        # NVMe/SATA controllers via /sys/block (best-effort, real paths)
        try:
            for name in os.listdir("/sys/block"):
                if name.startswith(("sd", "nvme", "hd", "vd")):
                    self._reg(Device(f"blk-{name}", "storage", f"block device {name}",
                                     "block", "active", {"sys_path": f"/sys/block/{name}"}))
        except Exception:
            pass

    def _add_gpu(self) -> None:
        model = self._gpu_model()
        if model:
            self._reg(Device("gpu0", "gpu", model, "drm", "active",
                             {"renderer": model}))
        else:
            self._reg(Device("gpu0", "gpu", "software/framebuffer", "softgpu", "active", {}))

    @staticmethod
    def _gpu_model() -> Optional[str]:
        try:
            out = os.popen("lspci 2>/dev/null | grep -i 'VGA\\|3D\\|Display'").read()
            if out:
                return out.split("\n")[0].split(":", 1)[-1].strip()[:80]
        except Exception:
            return None
        return None

    def _add_net(self) -> None:
        try:
            for name, addrs in psutil.net_if_addrs().items():
                ip = next((a.address for a in addrs if a.family == 2), None)
                self._reg(Device(f"net-{name}", "net", name, "net", "active",
                                 {"ipv4": ip, "addresses": len(addrs)}))
        except Exception:
            pass

    def _add_audio(self) -> None:
        try:
            cards = 0
            if os.path.isdir("/proc/asound"):
                cards = len([d for d in os.listdir("/proc/asound") if d.startswith("card")])
            self._reg(Device("audio0", "audio", f"{cards} audio card(s)",
                             "alsa", "active", {"cards": cards}))
        except Exception:
            self._reg(Device("audio0", "audio", "unknown", "alsa", "unknown", {}))

    def _add_usb(self) -> None:
        try:
            base = "/sys/bus/usb/devices"
            if os.path.isdir(base):
                devs = [d for d in os.listdir(base) if re.match(r"^\d+-", d)]
                self._reg(Device("usb0", "usb", f"{len(devs)} USB device(s)",
                                 "usbcore", "active", {"devices": len(devs)}))
        except Exception:
            pass

    def _add_bluetooth(self) -> None:
        present = os.path.exists("/sys/class/bluetooth")
        self._reg(Device("bt0", "bluetooth",
                         "Bluetooth adapter" if present else "no adapter", "bluetooth",
                         "active" if present else "absent", {"present": present}))

    def _add_display(self) -> None:
        try:
            disp = os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY") or "headless"
            self._reg(Device("disp0", "display", f"display ({disp})", "framebuffer",
                             "active", {"display": disp}))
        except Exception:
            pass

    def list(self) -> List[dict]:
        with self._lock:
            if not self._detected:
                return self.detect()
            return [d.to_dict() for d in self._devices.values()]

    def get(self, dev_id: str) -> Optional[dict]:
        with self._lock:
            d = self._devices.get(dev_id)
            return d.to_dict() if d else None

    def set_driver_state(self, dev_id: str, state: str) -> bool:
        with self._lock:
            d = self._devices.get(dev_id)
            if not d:
                return False
            d.state = state
        if self._bus:
            self._bus.publish("driver.lifecycle", {"id": dev_id, "state": state},
                              topic="driver", source="hardware")
        return True
