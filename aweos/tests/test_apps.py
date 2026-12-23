"""AWEOS application tests. Run: python -m pytest tests/ -v"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

import pytest
from aweos.runtime import bootstrap


@pytest.fixture
def os_env():
    kernel, apps = bootstrap()
    return kernel, apps


class TestFileManagerApp:
    def test_list_and_read(self, os_env):
        _, apps = os_env
        fm = apps["files"]
        fm.write("/tmp/test_fm.txt", "content")
        result = fm.read("/tmp/test_fm.txt")
        assert result["text"] == "content"
        fm.delete("/tmp/test_fm.txt")

    def test_search(self, os_env):
        _, apps = os_env
        fm = apps["files"]
        fm.write("/tmp/unique_search_file.txt", "x")
        results = fm.search("unique_search_file", "/tmp")
        assert any("unique_search_file" in r["name"] for r in results)
        fm.delete("/tmp/unique_search_file.txt")

    def test_usage(self, os_env):
        _, apps = os_env
        fm = apps["files"]
        usage = fm.usage()
        assert usage["total"] > 0


class TestTerminalApp:
    def test_run(self, os_env):
        _, apps = os_env
        term = apps["terminal"]
        result = term.run("echo test_aweos_terminal")
        assert "test_aweos_terminal" in result["stdout"]

    def test_sysinfo(self, os_env):
        _, apps = os_env
        term = apps["terminal"]
        info = term.sysinfo()
        assert "state" in info


class TestCalculatorApp:
    def test_arithmetic(self, os_env):
        _, apps = os_env
        calc = apps["calc"]
        assert calc.evaluate("2+3")["result"] == 5
        assert calc.evaluate("10/4")["result"] == 2.5
        assert calc.evaluate("2**10")["result"] == 1024
        assert calc.evaluate("(1+2)*3")["result"] == 9

    def test_error_handling(self, os_env):
        _, apps = os_env
        calc = apps["calc"]
        assert calc.evaluate("1/0")["ok"] is False
        assert calc.evaluate("__import__('os')")["ok"] is False

    def test_unary(self, os_env):
        _, apps = os_env
        calc = apps["calc"]
        assert calc.evaluate("-5+3")["result"] == -2


class TestBrowserApp:
    def test_bookmarks(self, os_env):
        _, apps = os_env
        browser = apps["browser"]
        browser.add_bookmark("https://example.com", "Example")
        bookmarks = browser.bookmarks()
        assert any(b["url"] == "https://example.com" for b in bookmarks)
        browser.remove_bookmark("https://example.com")

    def test_history(self, os_env):
        _, apps = os_env
        browser = apps["browser"]
        assert isinstance(browser.history(), list)


class TestTaskManagerApp:
    def test_list_processes(self, os_env):
        _, apps = os_env
        tm = apps["taskmgr"]
        procs = tm.list_processes()
        assert isinstance(procs, list)

    def test_host_processes(self, os_env):
        _, apps = os_env
        tm = apps["taskmgr"]
        procs = tm.host_processes()
        assert isinstance(procs, list)

    def test_system_metrics(self, os_env):
        _, apps = os_env
        tm = apps["taskmgr"]
        metrics = tm.system_metrics()
        assert "host" in metrics
        assert "memory" in metrics


class TestSystemMonitorApp:
    def test_overview(self, os_env):
        _, apps = os_env
        mon = apps["sysmon"]
        ov = mon.overview()
        assert "kernel" in ov
        assert "hardware" in ov
        assert "memory" in ov

    def test_hardware(self, os_env):
        _, apps = os_env
        mon = apps["sysmon"]
        hw = mon.hardware()
        assert len(hw) > 0
        # CPU and memory should always be detected
        classes = [d["class"] for d in hw]
        assert "cpu" in classes
        assert "memory" in classes


class TestSecurityCenterApp:
    def test_status(self, os_env):
        _, apps = os_env
        sec = apps["security"]
        status = sec.status()
        assert "session" in status
        assert "capabilities" in status

    def test_audit(self, os_env):
        _, apps = os_env
        sec = apps["security"]
        log = sec.audit_log(10)
        assert isinstance(log, list)


class TestControlCenterApp:
    def test_quick_status(self, os_env):
        _, apps = os_env
        cc = apps["control"]
        status = cc.quick_status()
        assert "wifi" in status
        assert "theme" in status


class TestRecoveryApp:
    def test_diagnose(self, os_env):
        _, apps = os_env
        rec = apps["recovery"]
        diag = rec.diagnose()
        assert "kernel_state" in diag

    def test_recover(self, os_env):
        _, apps = os_env
        rec = apps["recovery"]
        result = rec.recover()
        assert "memory_reclaimed" in result


class TestTextEditorApp:
    def test_open_save(self, os_env):
        _, apps = os_env
        editor = apps["editor"]
        editor.save("/tmp/test_editor.txt", "Hello from editor")
        result = editor.open("/tmp/test_editor.txt")
        assert result["text"] == "Hello from editor"
        editor.open  # just ensure method exists


class TestSettingsApp:
    def test_snapshot(self, os_env):
        _, apps = os_env
        settings = apps["settings"]
        snap = settings.snapshot()
        assert "theme" in snap
        assert "language" in snap

    def test_system_info(self, os_env):
        _, apps = os_env
        settings = apps["settings"]
        info = settings.system_info()
        assert info["os_name"] == "AWEOS"
