"""AWEOS Security Center application.

Surfaces real security state from the CELLKERNEL Security Manager: session
identity, capability sets, sandbox policies, the security audit log, firewall
status, and an honest secure-boot status (not provisioned on the host runtime).
"""
from __future__ import annotations

from typing import Dict, List

from . import App


class SecurityCenterApp(App):
    app_id = "com.awe.security"
    name = "Security Center"
    icon = "shield"
    category = "system"
    caps = ["cap.security.audit"]

    def status(self) -> Dict[str, object]:
        sec = self.kernel.security.status()
        net = self.kernel.get_service("network")
        sec["firewall"] = net.status() if net else {}
        return sec

    def audit_log(self, limit: int = 100) -> List[dict]:
        return self.kernel.security.audit_log(limit)

    def capabilities(self) -> List[str]:
        return self.kernel.security.status()["capabilities"]

    def sandbox_policy(self, app_id: str, requested_caps: List[str]) -> Dict[str, object]:
        return self.kernel.security.sandbox_for(app_id, requested_caps)

    def identity_fingerprint(self, data: str) -> str:
        return self.kernel.security.fingerprint(data.encode())

    def firewall_rules(self) -> List[dict]:
        return self.kernel.get_service("network").list_rules()

    def add_firewall_rule(self, action: str, host: str, port: int = None) -> dict:
        return self.kernel.get_service("network").add_rule(action, host, port)
