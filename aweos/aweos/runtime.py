"""AWEOS runtime bootstrap.

Boots the CELLKERNEL, registers every system service, installs the built-in
applications, and hands off to the desktop shell. This is the single entry point
that makes the entire OS one coherent, integrated system.
"""
from __future__ import annotations

from .kernel import CellKernel
from .services.servicemanager import ServiceManager
from .services.filesystem import FilesystemService
from .services.network import NetworkService
from .services.terminal import TerminalService
from .services.windowmanager import WindowManager
from .services.notifications import NotificationService
from .services.appstore import AppStoreService
from .services.settings import SettingsService
from .services.display import DisplayService

from .apps.filemanager import FileManagerApp
from .apps.terminal import TerminalApp
from .apps.settings import SettingsApp
from .apps.browser import BrowserApp
from .apps.taskmanager import TaskManagerApp
from .apps.sysmon import SystemMonitorApp
from .apps.controlcenter import ControlCenterApp
from .apps.security import SecurityCenterApp
from .apps.devstudio import DeveloperStudioApp
from .apps.extras import CalculatorApp, TextEditorApp, RecoveryApp
from .apps.appstore import AppStoreApp


def create_kernel(config_path=None) -> CellKernel:
    """Create and boot a fully wired CELLKERNEL."""
    kernel = CellKernel(config_path)
    kernel.boot()
    return kernel


def bootstrap(config_path=None):
    """Boot the kernel, start all services, install all apps. Returns (kernel, apps)."""
    kernel = create_kernel(config_path)

    # --- register system services (order matters for dependencies) ---
    sm = ServiceManager(kernel)
    kernel.register_service("servicemanager", sm)

    sm.register("filesystem", FilesystemService(kernel), description="Real filesystem access")
    sm.register("network", NetworkService(kernel), description="Real networking stack")
    sm.register("terminal", TerminalService(kernel), description="Real PTY shell sessions")
    sm.register("windowmanager", WindowManager(kernel), description="Window management")
    sm.register("notifications", NotificationService(kernel), depends=["kernel"],
                description="System notification center")
    sm.register("appstore", AppStoreService(kernel), description="Package management")
    sm.register("settings", SettingsService(kernel), description="System configuration")
    sm.register("display", DisplayService(kernel), depends=["settings"],
                description="Display & theme management")

    results = sm.start_all()
    kernel.log.info("runtime", f"services started: {results}")

    # --- install built-in applications ---
    apps = {
        "files": FileManagerApp(kernel),
        "terminal": TerminalApp(kernel),
        "settings": SettingsApp(kernel),
        "browser": BrowserApp(kernel),
        "taskmgr": TaskManagerApp(kernel),
        "sysmon": SystemMonitorApp(kernel),
        "control": ControlCenterApp(kernel),
        "security": SecurityCenterApp(kernel),
        "devstudio": DeveloperStudioApp(kernel),
        "calc": CalculatorApp(kernel),
        "editor": TextEditorApp(kernel),
        "recovery": RecoveryApp(kernel),
        "store": AppStoreApp(kernel),
    }
    for key, app in apps.items():
        app.on_launch()
        kernel.register_service(f"app.{app.app_id}", app)

    # register a convenience aggregation service for the desktop
    kernel.register_service("apps", _AppRegistry(apps))

    kernel.log.info("runtime", f"AWEOS runtime ready with {len(apps)} applications")
    return kernel, apps


class _AppRegistry:
    """Aggregation endpoint so the desktop can enumerate all apps."""

    def __init__(self, apps):
        self._apps = apps

    def list(self):
        return [
            {"key": k, "app_id": a.app_id, "name": a.name, "icon": a.icon,
             "category": a.category, "version": a.version, "caps": a.caps}
            for k, a in self._apps.items()
        ]

    def invoke(self, app_key, method, params=None):
        app = self._apps.get(app_key)
        if app is None:
            raise KeyError(app_key)
        fn = getattr(app, method, None)
        if fn is None:
            raise AttributeError(f"{app_key}.{method}")
        return fn(**(params or {}))
