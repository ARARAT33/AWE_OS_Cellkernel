"""AWEOS SDK — Application Development Framework.

This module provides the stable API for building AWEOS applications.
Developers create apps without modifying the kernel — they subclass ``App``,
declare capabilities in their manifest, and use the kernel IPC interface.

Quick start::

    from aweos.sdk import App, register_app

    class MyApp(App):
        app_id = "com.example.myapp"
        name = "My Application"
        caps = ["cap.app.launch"]

        def on_launch(self):
            self.notify("My App", "Hello from AWEOS!")
            return super().on_launch()

        def my_method(self, arg):
            # Use kernel services through IPC
            files = self.ipc("filesystem", "list_dir", {"path": "/"})
            return files

    register_app("myapp", MyApp)

API Reference
-------------

Class: App
    Base class for all AWEOS applications.

    Attributes:
        app_id (str): Unique application identifier (reverse-DNS).
        name (str): Human-readable application name.
        icon (str): Icon key for the launcher/dock.
        category (str): Application category (system, internet, utilities, etc).
        version (str): Application version.
        caps (list): Required capability strings.

    Methods:
        on_launch() -> dict: Called when the app starts. Override for init.
        on_close(): Called when the app closes. Override for cleanup.
        on_pause(): Called when the app loses focus.
        on_resume(): Called when the app regains focus.
        open_window(title, **bounds) -> int: Create a managed window.
        close_window(): Close the app's window.
        notify(title, body, level): Send a system notification.
        require(cap): Assert a capability (raises PermissionError if denied).
        ipc(service, method, params): Call a kernel service via IPC.

Capabilities:
    cap.kernel.manage      — Kernel management
    cap.system.configure   — System configuration
    cap.system.shutdown    — System shutdown
    cap.process.supervise  — Process supervision
    cap.process.kill       — Process termination
    cap.storage.mount      — Filesystem access
    cap.storage.format     — Disk formatting
    cap.network.configure  — Network configuration
    cap.network.bind       — Network access
    cap.security.audit     — Security log access
    cap.app.install        — Package installation
    cap.app.launch         — Application launching
    cap.hardware.manage    — Hardware management
    cap.identity.manage    — Identity management

Kernel IPC Services:
    kernel      — status, uptime, shutdown
    process     — spawn, list, get, kill, usage, host_snapshot
    memory      — stats, allocate, free, list
    hardware    — list, detect, get
    security    — status, audit, check, authenticate, sandbox_for
    config      — get, set, snapshot
    filesystem  — list_dir, read_file, write_file, create_dir, delete, rename, copy, move, search, usage
    network     — interfaces, status, resolve, ping, fetch_url, add_rule, set_firewall
    terminal    — open_session, write, read, close, list_sessions, run_command
    windowmanager — create_window, close_window, focus, move, resize, minimize, maximize, snap, handle_shortcut
    notifications — notify, list, mark_read, clear
    appstore    — discover, install, remove, list_installed, updates
    settings    — snapshot, set, set_theme, set_accent, set_language, set_scale, system_info
    display     — info, set_theme, set_wallpaper, set_scale, set_brightness

Events (subscribe via kernel.events.subscribe):
    kernel.boot.phase    — Boot phase transitions
    hardware.changed     — Hardware detection/update
    process.spawn/exit   — Process lifecycle
    service.state        — Service state changes
    security.event       — Security events
    config.changed       — Configuration changes
    notification         — Notifications
    resource.pressure    — Resource pressure warnings
    driver.lifecycle     — Driver state changes
"""
from .apps import App

__all__ = ["App", "register_app"]


def register_app(key: str, app_class) -> None:
    """Register an application class with the AWEOS runtime.

    This is called during runtime bootstrap. Third-party apps should be
    added to the ``apps`` dict in ``runtime.py`` or discovered through
    the app store.
    """
    # This function documents the registration pattern.
    # Actual registration happens in runtime.bootstrap().
    pass
