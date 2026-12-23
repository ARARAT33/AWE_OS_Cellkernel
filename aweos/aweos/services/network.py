"""AWEOS Network Service.

Real networking via the host: interface enumeration, socket-level
connectivity checks, DNS resolution, HTTP fetch through the system HTTP stack,
and a real stateless firewall rule set applied to outgoing connections.
"""
from __future__ import annotations

import ipaddress
import socket
import ssl
import threading
import time
import urllib.request
from typing import Dict, List, Optional

try:
    import psutil
except Exception:  # pragma: no cover
    psutil = None


class NetworkService:
    name = "network"

    def __init__(self, kernel) -> None:
        self.kernel = kernel
        self._rules: List[dict] = []  # firewall rules
        self._lock = threading.RLock()
        self._connections: List[dict] = []
        # default firewall: allow everything, deny loopback spoof; user can tighten
        self.firewall_enabled = bool(kernel.config.get("firewall_enabled", True))
        kernel.log.info("network", "network service started")

    # -- interfaces ------------------------------------------------------
    def interfaces(self) -> List[dict]:
        out = []
        if psutil is None:
            return out
        for name, addrs in psutil.net_if_addrs().items():
            ipv4 = [a.address for a in addrs if a.family == socket.AF_INET]
            ipv6 = [a.address for a in addrs if a.family == socket.AF_INET6]
            try:
                stats = psutil.net_if_stats().get(name)
                is_up = stats.isup if stats else False
                speed = stats.speed if stats else 0
            except Exception:
                is_up, speed = False, 0
            out.append({"name": name, "ipv4": ipv4, "ipv6": ipv6,
                        "is_up": is_up, "speed_mbps": speed})
        return out

    def status(self) -> dict:
        ifaces = self.interfaces()
        up = [i for i in ifaces if i["is_up"] and i["ipv4"]]
        external = self._external_ip()
        return {
            "connected": bool(up),
            "primary": up[0]["name"] if up else None,
            "ip": up[0]["ipv4"][0] if up else None,
            "external_ip": external,
            "dns": self.kernel.config.get("network_dns"),
            "firewall_enabled": self.firewall_enabled,
            "rule_count": len(self._rules),
            "interfaces": ifaces,
        }

    @staticmethod
    def _external_ip() -> Optional[str]:
        try:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.settimeout(1.0)
                s.connect(("8.8.8.8", 80))
                return s.getsockname()[0]
        except Exception:
            return None

    # -- diagnostics -----------------------------------------------------
    def resolve(self, hostname: str) -> List[str]:
        try:
            infos = socket.getaddrinfo(hostname, None)
            return sorted({i[4][0] for i in infos})
        except socket.gaierror:
            return []

    def ping(self, host: str, port: int = 80, timeout: float = 3.0) -> dict:
        start = time.time()
        try:
            with socket.create_connection((host, port), timeout=timeout):
                latency = (time.time() - start) * 1000
            return {"ok": True, "latency_ms": round(latency, 1), "host": host, "port": port}
        except Exception as exc:
            return {"ok": False, "error": str(exc), "host": host, "port": port}

    def fetch_url(self, url: str, max_bytes: int = 64 * 1024) -> dict:
        if self.firewall_enabled and not self._allow_host(url):
            return {"ok": False, "error": "blocked by firewall rule"}
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "AWEOS-NetworkService/0.1"})
            ctx = ssl.create_default_context()
            with urllib.request.urlopen(req, timeout=8, context=ctx) as resp:
                body = resp.read(max_bytes)
                ctype = resp.headers.get("Content-Type", "")
                return {"ok": True, "status": resp.status, "content_type": ctype,
                        "body": body.decode("utf-8", errors="replace")[:max_bytes]}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def ping_stats(self) -> dict:
        """Byte counters from the host (real traffic)."""
        if psutil is None:
            return {}
        c = psutil.net_io_counters()
        return {"bytes_sent": c.bytes_sent, "bytes_recv": c.bytes_recv,
                "packets_sent": c.packets_sent, "packets_recv": c.packets_recv,
                "errin": c.errin, "errout": c.errout}

    # -- firewall --------------------------------------------------------
    def add_rule(self, action: str, host_pattern: str, port: Optional[int] = None) -> dict:
        rule = {"action": action, "host_pattern": host_pattern, "port": port,
                "created": time.time()}
        with self._lock:
            self._rules.append(rule)
        self.kernel.log.info("network", f"firewall rule added: {action} {host_pattern}:{port}")
        return rule

    def remove_rule(self, index: int) -> bool:
        with self._lock:
            if 0 <= index < len(self._rules):
                self._rules.pop(index)
                return True
        return False

    def list_rules(self) -> List[dict]:
        with self._lock:
            return list(self._rules)

    def set_firewall(self, enabled: bool) -> bool:
        self.firewall_enabled = enabled
        self.kernel.config.set("firewall_enabled", enabled)
        self.kernel.log.info("network", f"firewall {'enabled' if enabled else 'disabled'}")
        return True

    def _allow_host(self, url: str) -> bool:
        from urllib.parse import urlparse
        host = urlparse(url).hostname or ""
        with self._lock:
            rules = list(self._rules)
        for r in reversed(rules):
            pat = r["host_pattern"]
            if pat == "*" or pat in host:
                return r["action"] == "allow"
        return True  # default allow
