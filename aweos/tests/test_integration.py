"""AWEOS integration tests — verify CELLKERNEL powers the entire system."""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

import pytest
from aweos.runtime import bootstrap
from aweos.kernel import KernelState


@pytest.fixture(scope="module")
def os_env():
    return bootstrap()


class TestKernelIntegration:
    def test_kernel_is_running(self, os_env):
        kernel, _ = os_env
        assert kernel.state in (KernelState.RUNNING, KernelState.DEGRADED)

    def test_all_subsystems_initialized(self, os_env):
        kernel, _ = os_env
        for name in ["memory.init", "scheduler.start", "security.init", "services.start"]:
            assert name in kernel.subsystems
            assert kernel.subsystems[name].ok is True

    def test_ipc_services_registered(self, os_env):
        kernel, _ = os_env
        svc_names = kernel.ipc.list_services()
        # Core kernel services must be registered
        for core in ["kernel", "process", "memory", "hardware", "security", "config"]:
            assert core in svc_names
        # System services must be registered
        for svc in ["filesystem", "network", "terminal", "windowmanager",
                     "notifications", "appstore", "settings", "display"]:
            assert svc in svc_names

    def test_apps_registered_as_services(self, os_env):
        kernel, _ = os_env
        for app_id in ["app.com.awe.files", "app.com.awe.terminal", "app.com.awe.settings",
                        "app.com.awe.browser", "app.com.awe.taskmgr", "app.com.awe.sysmon",
                        "app.com.awe.control", "app.com.awe.security", "app.com.awe.devstudio",
                        "app.com.awe.calc", "app.com.awe.texteditor", "app.com.awe.recovery"]:
            assert app_id in kernel.ipc.list_services()


class TestServiceIntegration:
    def test_service_manager_all_running(self, os_env):
        kernel, _ = os_env
        sm = kernel.get_service("servicemanager")
        health = sm.health()
        assert health["running"] >= 8  # all 8 system services

    def test_services_communicate_through_kernel(self, os_env):
        """Apps reach services through kernel IPC, not direct imports."""
        kernel, _ = os_env
        # App -> kernel IPC -> filesystem service
        result = kernel.ipc.request("apps", "invoke",
                                    {"app_key": "files", "method": "usage",
                                     "params": {}})
        assert result["total"] > 0

    def test_settings_change_propagates(self, os_env):
        """Changing a setting fires an event that the whole system observes."""
        kernel, _ = os_env
        received = []
        kernel.events.subscribe("config.changed", lambda ev: received.append(ev))
        kernel.get_service("settings").set_theme("light")
        assert len(received) >= 1
        assert received[0].data["key"] == "theme"
        # restore
        kernel.get_service("settings").set_theme("dark")

    def test_security_boundary_enforced(self, os_env):
        """Capability checks actually deny unauthorized operations."""
        kernel, _ = os_env
        kernel.security.authenticate("guest", "guest")
        assert kernel.security.check("cap.kernel.manage") is False
        # restore admin session
        kernel.security.authenticate("aweos", "admin")

    def test_window_management_via_ipc(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("test.app", "Integration Test")
        assert w.id > 0
        wm.snap(w.id, "left")
        wins = wm.all_windows()
        target = next(x for x in wins if x["id"] == w.id)
        assert target["width"] == 640
        wm.close_window(w.id)

    def test_real_filesystem_via_app(self, os_env):
        """File Manager operates on real files through kernel IPC."""
        kernel, _ = os_env
        # create via app API
        kernel.ipc.request("apps", "invoke",
                           {"app_key": "files", "method": "write",
                            "params": {"path": "/tmp/integration_test.txt", "text": "integration"}})
        result = kernel.ipc.request("apps", "invoke",
                                    {"app_key": "files", "method": "read",
                                     "params": {"path": "/tmp/integration_test.txt"}})
        assert result["text"] == "integration"
        # verify real file exists
        fs = kernel.get_service("filesystem")
        real_path = "/tmp/integration_test.txt"
        assert os.path.isfile(real_path)
        # cleanup
        kernel.ipc.request("apps", "invoke",
                           {"app_key": "files", "method": "delete",
                            "params": {"path": "/tmp/integration_test.txt"}})

    def test_real_process_execution(self, os_env):
        """Terminal executes real commands through kernel IPC."""
        kernel, _ = os_env
        result = kernel.ipc.request("apps", "invoke",
                                    {"app_key": "terminal", "method": "run",
                                     "params": {"cmd": "uname -s"}})
        assert result["rc"] == 0
        assert "Linux" in result["stdout"]  # or Darwin on macOS

    def test_real_hardware_detection(self, os_env):
        """System Monitor reports real hardware via kernel hardware manager."""
        kernel, _ = os_env
        result = kernel.ipc.request("apps", "invoke",
                                    {"app_key": "sysmon", "method": "hardware", "params": {}})
        assert len(result) > 0
        classes = [d["class"] for d in result]
        assert "cpu" in classes

    def test_app_store_install_through_ipc(self, os_env):
        """App installation uses real sandbox provisioning via kernel security."""
        kernel, _ = os_env
        # appstore is a service, accessed via kernel IPC
        result = kernel.ipc.request("appstore", "install", {"pkg_id": "com.awe.calc"})
        assert result["ok"] is True
        # verify sandbox directory really created
        app_dir = os.path.expanduser("~/.aweos/apps/com.awe.calc")
        assert os.path.isdir(app_dir)
        assert os.path.isfile(os.path.join(app_dir, "manifest.json"))
        # verify signature exists
        assert os.path.isfile(os.path.join(app_dir, "signature.sig"))
        # cleanup
        kernel.ipc.request("appstore", "remove", {"pkg_id": "com.awe.calc"})


class TestI18nIntegration:
    def test_all_locales_exist(self):
        from aweos.i18n import LOCALE_DIR, SUPPORTED
        for lang in SUPPORTED:
            path = os.path.join(LOCALE_DIR, f"{lang}.json")
            assert os.path.isfile(path), f"Missing locale: {lang}"

    def test_translator_switch(self):
        from aweos.i18n.translate import Translator
        t = Translator()
        assert t.get("os.name") == "AWEOS"
        assert t.set_language("hy") is True
        assert t.get("menu.applications") == "Ծրագրեր"
        assert t.set_language("ru") is True
        assert t.get("menu.applications") == "Приложения"
        assert t.rtl() is False
        assert t.set_language("ar") is True
        assert t.rtl() is True

    def test_fallback(self):
        from aweos.i18n.translate import Translator
        t = Translator()
        # unknown key falls back to the key itself
        assert t.get("nonexistent.key") == "nonexistent.key"
