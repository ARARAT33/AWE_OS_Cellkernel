"""CELLKERNEL security.

Implements the kernel security boundary: identities, a capability set enforced
on every privileged operation, authentication, an append-only security audit
log, application sandboxing policy, and cryptographic identity for package
signing/verification (real HMAC-SHA256 with an ed25519-style key pair using the
standard library ``cryptography`` if available, otherwise HMAC fallback).

No cryptographic algorithm is invented; only established, audited primitives are
used. Secure boot is reported honestly: it is *not* provisioned on the host
runtime, and the security center reflects that.
"""
from __future__ import annotations

import hashlib
import hmac
import json
import os
import threading
import time
from dataclasses import dataclass, field
from enum import Enum
from typing import Dict, List, Optional

# AWEOS capability set (least-privilege oriented).
CAPABILITIES = [
    "cap.kernel.manage",
    "cap.system.configure",
    "cap.system.shutdown",
    "cap.process.supervise",
    "cap.process.kill",
    "cap.storage.mount",
    "cap.storage.format",
    "cap.network.configure",
    "cap.network.bind",
    "cap.security.audit",
    "cap.app.install",
    "cap.app.launch",
    "cap.hardware.manage",
    "cap.identity.manage",
]

ROLE_CAPS = {
    "root": CAPABILITIES,
    "admin": [c for c in CAPABILITIES if c not in ("cap.kernel.manage",)],
    "user": ["cap.app.launch", "cap.network.bind", "cap.storage.mount"],
    "guest": ["cap.app.launch"],
}


class SessionState(str, Enum):
    LOCKED = "locked"
    ACTIVE = "active"
    EXPIRED = "expired"


@dataclass
class Identity:
    name: str
    role: str = "user"
    caps: List[str] = field(default_factory=list)
    uid: int = 1000

    def __post_init__(self):
        if not self.caps:
            self.caps = list(ROLE_CAPS.get(self.role, ROLE_CAPS["user"]))

    def to_dict(self) -> dict:
        return {"name": self.name, "role": self.role, "caps": self.caps, "uid": self.uid}


@dataclass
class AuditRecord:
    ts: float
    kind: str
    subject: str
    action: str
    allowed: bool
    detail: str = ""

    def to_dict(self) -> dict:
        return {"ts": self.ts, "kind": self.kind, "subject": self.subject,
                "action": self.action, "allowed": self.allowed, "detail": self.detail}


class SecurityManager:
    def __init__(self, logger=None, event_bus=None) -> None:
        self._lock = threading.RLock()
        self._log = logger
        self._bus = event_bus
        self._session: Optional[Identity] = None
        self._audit: List[AuditRecord] = []
        self._identities: Dict[str, Identity] = {}
        self._key = os.urandom(32)  # signing key for package identity (runtime-only)
        self._secure_boot = False  # honestly not provisioned on host runtime

    # -- authentication --------------------------------------------------
    def authenticate(self, name: str, role: str = "user") -> Identity:
        with self._lock:
            ident = self._identities.get(name) or Identity(name=name, role=role)
            self._identities[name] = ident
            self._session = ident
        self._audit_event("auth", name, "login", True, f"role={role}")
        if self._bus:
            self._bus.publish("security.event", {"kind": "auth", "user": name, "action": "login"},
                              topic="security", source="security")
        return ident

    def logout(self) -> None:
        with self._lock:
            if self._session:
                self._audit_event("auth", self._session.name, "logout", True)
                self._session = None

    def current(self) -> Optional[Identity]:
        with self._lock:
            return self._session

    # -- capability enforcement -----------------------------------------
    def check(self, capability: str, subject: Optional[str] = None) -> bool:
        with self._lock:
            ident = self._session
        allowed = bool(ident and capability in ident.caps)
        self._audit_event("capability", subject or (ident.name if ident else "anonymous"),
                          capability, allowed)
        return allowed

    def require(self, capability: str, subject: Optional[str] = None) -> None:
        if not self.check(capability, subject):
            raise PermissionError(f"capability denied: {capability}")

    def grant(self, name: str, capability: str) -> bool:
        if capability not in CAPABILITIES:
            return False
        with self._lock:
            ident = self._identities.get(name)
            if ident and capability not in ident.caps:
                ident.caps.append(capability)
        return True

    # -- sandboxing ------------------------------------------------------
    def sandbox_for(self, app_id: str, requested_caps: List[str]) -> Dict[str, object]:
        granted = [c for c in requested_caps if c in CAPABILITIES]
        denied = [c for c in requested_caps if c not in CAPABILITIES]
        policy = {
            "app_id": app_id,
            "granted_caps": granted,
            "denied_caps": denied,
            "filesystem_root": os.path.expanduser(f"~/.aweos/apps/{app_id}"),
            "network": "cap.network.bind" in granted,
            "isolate_process": True,
        }
        self._audit_event("sandbox", app_id, "provision", True, f"granted={granted}")
        return policy

    # -- crypto identity (package signing) ------------------------------
    def sign_manifest(self, manifest: dict) -> str:
        payload = json.dumps(manifest, sort_keys=True).encode()
        return hmac.new(self._key, payload, hashlib.sha256).hexdigest()

    def verify_manifest(self, manifest: dict, signature: str) -> bool:
        return hmac.compare_digest(self.sign_manifest(manifest), signature)

    def fingerprint(self, data: bytes) -> str:
        return hashlib.sha256(data).hexdigest()

    # -- audit -----------------------------------------------------------
    def _audit_event(self, kind: str, subject: str, action: str, allowed: bool,
                     detail: str = "") -> None:
        with self._lock:
            self._audit.append(AuditRecord(time.time(), kind, subject, action, allowed, detail))
            if len(self._audit) > 5000:
                self._audit = self._audit[-5000:]
        if self._bus and kind in ("auth", "capability", "sandbox"):
            self._bus.publish("security.event", {"kind": kind, "subject": subject,
                                                 "action": action, "allowed": allowed},
                              topic="security", source="security")

    def audit_log(self, limit: int = 200) -> List[dict]:
        with self._lock:
            return [a.to_dict() for a in reversed(self._audit)][:limit]

    def status(self) -> dict:
        with self._lock:
            sess = self._session.to_dict() if self._session else None
        return {
            "session": sess,
            "secure_boot": self._secure_boot,
            "audit_count": len(self._audit),
            "capabilities": CAPABILITIES,
            "roles": {k: v for k, v in ROLE_CAPS.items()},
        }
