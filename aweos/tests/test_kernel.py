"""CELLKERNEL core tests. Run: python -m pytest tests/ -v"""
import os
import sys
import tempfile

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

import pytest
from aweos.kernel import CellKernel, KernelState
from aweos.kernel.events import EventBus, KernelEvent
from aweos.kernel.ipc import IPCBus
from aweos.kernel.logger import KernelLogger
from aweos.kernel.sysconfig import ConfigStore, KernelConfig
from aweos.kernel.memory import MemoryManager, Prot
from aweos.kernel.security import SecurityManager, CAPABILITIES


class TestEventBus:
    def test_publish_subscribe(self):
        bus = EventBus()
        received = []
        bus.subscribe("test", lambda ev: received.append(ev))
        bus.publish("test", {"value": 42})
        assert len(received) == 1
        assert received[0].data["value"] == 42

    def test_unsubscribe(self):
        bus = EventBus()
        received = []
        unsub = bus.subscribe("test", lambda ev: received.append(ev))
        bus.publish("test")
        unsub()
        bus.publish("test")
        assert len(received) == 1

    def test_history(self):
        bus = EventBus()
        for i in range(5):
            bus.publish("evt", {"i": i})
        hist = bus.recent(limit=3)
        assert len(hist) == 3
        assert hist[0].data["i"] == 4

    def test_handler_error_isolated(self):
        bus = EventBus()
        received = []

        def bad(ev):
            raise ValueError("bad")

        bus.subscribe("test", bad)
        bus.subscribe("test", lambda ev: received.append(ev))
        bus.publish("test")
        assert len(received) == 1

    def test_subscribe_all(self):
        bus = EventBus()
        received = []
        bus.subscribe_all(lambda ev: received.append(ev))
        bus.publish("a")
        bus.publish("b")
        assert len(received) == 2


class TestIPCBus:
    def test_channels(self):
        bus = IPCBus()
        received = []
        bus.subscribe("ch", lambda msg: received.append(msg))
        bus.publish("ch", {"x": 1})
        assert len(received) == 1

    def test_rpc(self):
        bus = IPCBus()
        bus.register_service("svc", lambda m, p: {"method": m, **p})
        result = bus.request("svc", "echo", {"text": "hi"})
        assert result["method"] == "echo"
        assert result["text"] == "hi"

    def test_unknown_service(self):
        bus = IPCBus()
        with pytest.raises(KeyError):
            bus.request("nope", "method")


class TestConfigStore:
    def test_default_valid(self):
        cfg = KernelConfig()
        assert cfg.validate() == []

    def test_invalid_value(self):
        cfg = KernelConfig(theme="nonexistent")
        assert len(cfg.validate()) > 0

    def test_set_and_persist(self):
        with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as f:
            path = f.name
        try:
            store = ConfigStore(path)
            errors = store.set("theme", "light")
            assert errors == []
            assert store.get("theme") == "light"
            # reload
            store2 = ConfigStore(path)
            store2.load()
            assert store2.get("theme") == "light"
        finally:
            os.unlink(path)

    def test_invalid_set_rolls_back(self):
        store = ConfigStore()
        errors = store.set("theme", "invalid-theme")
        assert len(errors) > 0
        assert store.get("theme") == "dark"  # unchanged


class TestMemoryManager:
    def test_allocate_free(self):
        mm = MemoryManager()
        h = mm.allocate(1024, tag="test")
        assert h is not None
        assert mm.free(h) is True
        assert mm.free(h) is False

    def test_heap_limit(self):
        mm = MemoryManager(heap_limit=1000)
        assert mm.allocate(500, tag="a") is not None
        assert mm.allocate(600, tag="b") is None

    def test_protect(self):
        mm = MemoryManager()
        h = mm.allocate(128, tag="p")
        assert mm.protect(h, Prot.READ.value) is True

    def test_reclaim(self):
        mm = MemoryManager()
        mm.allocate(100, tag="transient.a")
        mm.allocate(200, tag="transient.b")
        mm.allocate(300, tag="keep")
        freed = mm.reclaim("transient")
        assert freed == 2
        stats = mm.stats()
        assert stats["kernel_used_bytes"] == 300

    def test_stats(self):
        mm = MemoryManager()
        mm.allocate(512, tag="s")
        s = mm.stats()
        assert s["kernel_used_bytes"] == 512
        assert s["kernel_alloc_count"] == 1


class TestSecurityManager:
    def test_authenticate(self):
        sm = SecurityManager()
        ident = sm.authenticate("alice", "admin")
        assert ident.name == "alice"
        assert ident.role == "admin"
        assert sm.current() is not None

    def test_capability_check(self):
        sm = SecurityManager()
        sm.authenticate("root_user", "root")
        assert sm.check("cap.kernel.manage") is True
        sm.logout()
        assert sm.check("cap.kernel.manage") is False

    def test_user_role(self):
        sm = SecurityManager()
        sm.authenticate("normal", "user")
        assert sm.check("cap.app.launch") is True
        assert sm.check("cap.kernel.manage") is False

    def test_require_raises(self):
        sm = SecurityManager()
        sm.authenticate("guest", "guest")
        with pytest.raises(PermissionError):
            sm.require("cap.kernel.manage")

    def test_sign_verify(self):
        sm = SecurityManager()
        manifest = {"id": "test", "version": "1.0"}
        sig = sm.sign_manifest(manifest)
        assert sm.verify_manifest(manifest, sig) is True
        assert sm.verify_manifest({"id": "tampered"}, sig) is False

    def test_sandbox(self):
        sm = SecurityManager()
        policy = sm.sandbox_for("app.test", ["cap.app.launch", "cap.fake.cap"])
        assert "cap.app.launch" in policy["granted_caps"]
        assert "cap.fake.cap" in policy["denied_caps"]

    def test_audit_log(self):
        sm = SecurityManager()
        sm.authenticate("tester", "user")
        sm.check("cap.app.launch")
        log = sm.audit_log()
        assert len(log) >= 2

    def test_fingerprint(self):
        sm = SecurityManager()
        fp = sm.fingerprint(b"hello")
        assert len(fp) == 64  # SHA-256 hex


class TestCellKernel:
    def test_boot(self):
        k = CellKernel()
        result = k.boot()
        assert k.state in (KernelState.RUNNING, KernelState.DEGRADED)
        assert "memory.init" in result

    def test_service_registry(self):
        k = CellKernel()
        k.boot()

        class MyService:
            def hello(self, name="world"):
                return f"hello {name}"

        k.register_service("mysvc", MyService())
        result = k.ipc.request("mysvc", "hello", {"name": "AWEOS"})
        assert result == "hello AWEOS"

    def test_status(self):
        k = CellKernel()
        k.boot()
        s = k.status()
        assert "state" in s
        assert "config" in s

    def test_recover(self):
        k = CellKernel()
        k.boot()
        result = k.recover()
        assert "memory_reclaimed" in result

    def test_notify(self):
        k = CellKernel()
        k.boot()
        received = []
        k.events.subscribe("notification", lambda ev: received.append(ev))
        k.notify("Test", "Body", "info")
        assert len(received) == 1
