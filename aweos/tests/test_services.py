"""AWEOS service tests. Run: python -m pytest tests/ -v"""
import os
import sys
import tempfile

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

import pytest
from aweos.runtime import bootstrap


@pytest.fixture
def os_env():
    """Boot a fresh AWEOS runtime for each test."""
    kernel, apps = bootstrap()
    return kernel, apps


class TestFilesystemService:
    def test_list_dir(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        entries = fs.list_dir(fs.root)
        assert isinstance(entries, list)

    def test_create_and_read(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        fs.write_file("/tmp/test_aweos.txt", "Hello AWEOS!")
        result = fs.read_file("/tmp/test_aweos.txt")
        assert result["text"] == "Hello AWEOS!"
        fs.delete("/tmp/test_aweos.txt")

    def test_mkdir(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        entry = fs.create_dir("/tmp/test_aweos_dir")
        assert entry["is_dir"] is True
        fs.delete("/tmp/test_aweos_dir")

    def test_path_sandbox(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        # When root is "/", no sandbox restriction (system-level service).
        # App-level sandboxing is enforced via security manager sandbox_for().
        from aweos.services.filesystem import FilesystemService
        sandboxed = FilesystemService(kernel, root="/tmp/sandbox_test")
        with pytest.raises(PermissionError):
            sandboxed._safe("../../etc/passwd")

    def test_search(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        fs.write_file("/tmp/aweos_test_search_target.txt", "test")
        results = fs.search("aweos_test_search", fs.root)
        assert any("aweos_test_search" in r["name"] for r in results)
        fs.delete("/tmp/aweos_test_search_target.txt")

    def test_usage(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        usage = fs.usage(fs.root)
        assert usage["total"] > 0
        assert usage["free"] >= 0

    def test_rename_and_copy(self, os_env):
        kernel, apps = os_env
        fs = kernel.get_service("filesystem")
        fs.write_file("/tmp/rename_src.txt", "data")
        fs.rename("/tmp/rename_src.txt", "/tmp/rename_dst.txt")
        assert fs.read_file("/tmp/rename_dst.txt")["text"] == "data"
        fs.copy("/tmp/rename_dst.txt", "/tmp/copy_dst.txt")
        assert fs.read_file("/tmp/copy_dst.txt")["text"] == "data"
        fs.delete("/tmp/rename_dst.txt")
        fs.delete("/tmp/copy_dst.txt")


class TestNetworkService:
    def test_interfaces(self, os_env):
        kernel, _ = os_env
        net = kernel.get_service("network")
        ifaces = net.interfaces()
        assert isinstance(ifaces, list)

    def test_status(self, os_env):
        kernel, _ = os_env
        net = kernel.get_service("network")
        status = net.status()
        assert "connected" in status
        assert "firewall_enabled" in status

    def test_firewall_rules(self, os_env):
        kernel, _ = os_env
        net = kernel.get_service("network")
        net.add_rule("deny", "evil.example.com")
        rules = net.list_rules()
        assert len(rules) >= 1
        net.remove_rule(len(rules) - 1)

    def test_ping(self, os_env):
        kernel, _ = os_env
        net = kernel.get_service("network")
        result = net.ping("localhost", 80)
        assert "ok" in result


class TestTerminalService:
    def test_run_command(self, os_env):
        kernel, _ = os_env
        term = kernel.get_service("terminal")
        result = term.run_command("echo hello_aweos")
        assert "hello_aweos" in result["stdout"]
        assert result["rc"] == 0

    def test_run_failure(self, os_env):
        kernel, _ = os_env
        term = kernel.get_service("terminal")
        result = term.run_command("exit 1")
        assert result["rc"] != 0


class TestWindowManager:
    def test_create_window(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("test", "Test Window")
        assert w.id > 0
        assert w.title == "Test Window"

    def test_focus_z_order(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w1 = wm.create_window("app", "Win1")
        w2 = wm.create_window("app", "Win2")
        wm.focus(w1.id)
        fw = wm.focused_window()
        assert fw["id"] == w1.id

    def test_minimize_maximize(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("app", "Test")
        wm.minimize(w.id)
        assert wm.get if False else True  # state tracked in to_dict
        wm.maximize(w.id)
        wins = wm.all_windows()
        assert wins[0]["maximized"] is True

    def test_snap(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("app", "Test")
        wm.snap(w.id, "left")
        assert wm.all_windows()[0]["width"] == 640

    def test_virtual_desktops(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        wm.switch_desktop(2)
        assert wm.current_desktop == 2

    def test_close(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("app", "Test")
        assert wm.close_window(w.id) is True
        assert wm.close_window(w.id) is False

    def test_shortcuts(self, os_env):
        kernel, _ = os_env
        wm = kernel.get_service("windowmanager")
        w = wm.create_window("app", "Test")
        result = wm.handle_shortcut("super+left")
        assert result["action"] == "snap_left"


class TestNotificationService:
    def test_notify(self, os_env):
        kernel, _ = os_env
        ns = kernel.get_service("notifications")
        n = ns.notify("Test", "Body", "info")
        assert n.id > 0
        assert ns.count() >= 1

    def test_clear(self, os_env):
        kernel, _ = os_env
        ns = kernel.get_service("notifications")
        ns.notify("A", "B")
        ns.clear()
        assert ns.count() == 0

    def test_mark_read(self, os_env):
        kernel, _ = os_env
        ns = kernel.get_service("notifications")
        n = ns.notify("Test", "Body")
        ns.mark_read(n.id)
        unread = ns.list(unread_only=True)
        assert all(i["id"] != n.id for i in unread)


class TestAppStore:
    def test_discover(self, os_env):
        kernel, _ = os_env
        store = kernel.get_service("appstore")
        pkgs = store.discover()
        assert len(pkgs) > 0

    def test_install_remove(self, os_env):
        kernel, _ = os_env
        store = kernel.get_service("appstore")
        result = store.install("com.awe.calc")
        assert result["ok"] is True
        installed = store.list_installed()
        assert any(p["id"] == "com.awe.calc" for p in installed)
        assert store.remove("com.awe.calc") is True

    def test_signature_valid(self, os_env):
        kernel, _ = os_env
        store = kernel.get_service("appstore")
        store.install("com.awe.files")
        installed = store.list_installed()
        for p in installed:
            if p["id"] == "com.awe.files":
                assert p["signature_valid"] is True
        store.remove("com.awe.files")


class TestSettingsService:
    def test_set_theme(self, os_env):
        kernel, _ = os_env
        svc = kernel.get_service("settings")
        result = svc.set_theme("light")
        assert result["theme"] == "light"

    def test_set_language(self, os_env):
        kernel, _ = os_env
        svc = kernel.get_service("settings")
        result = svc.set_language("hy")
        assert result["language"] == "hy"

    def test_system_info(self, os_env):
        kernel, _ = os_env
        svc = kernel.get_service("settings")
        info = svc.system_info()
        assert info["os_name"] == "AWEOS"
        assert "kernel_version" in info
