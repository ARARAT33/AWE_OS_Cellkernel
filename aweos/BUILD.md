# AWEOS Host Runtime — Build & Run

## Prerequisites

- Python 3.10+
- pip

## Installation

```bash
cd aweos
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt
```

## Run the Desktop

```bash
python run_aweos.py --host 0.0.0.0 --port 5173
```

Open `http://localhost:5173` in a browser.

## Run Tests

```bash
python -m pytest tests/ -v
```

## Architecture

```
Browser (Desktop UI)
   ↕ REST API + WebSocket
Flask Desktop Server (desktop/server.py)
   ↕ IPC Bus
CELLKERNEL (kernel/)
   ├── EventBus        — pub/sub system events
   ├── IPCBus          — service RPC + channels
   ├── ProcessManager  — real process supervision (psutil)
   ├── MemoryManager   — allocation tracking + host memory
   ├── HardwareManager — real hardware detection (/sys, /proc, psutil)
   ├── SecurityManager — capabilities, audit, sandboxing, crypto identity
   ├── ConfigStore     — validated persistent configuration
   └── KernelLogger    — ring-buffered diagnostics

System Services (services/)
   ├── ServiceManager  — lifecycle, health, dependencies
   ├── Filesystem      — real FS operations with sandboxing
   ├── Network         — interfaces, DNS, ping, firewall
   ├── Terminal        — real PTY shell sessions
   ├── WindowManager   — windows, z-order, snap, virtual desktops
   ├── Notifications   — event-driven notification center
   ├── AppStore        — package management with signed manifests
   ├── Settings        — system-wide configuration with event propagation
   └── Display         — theme, wallpaper, brightness

Applications (apps/) — 12 apps, all using real kernel APIs
   Files · Terminal · Settings · Browser · Task Manager · System Monitor
   Control Center · Security Center · Developer Studio · Calculator
   Text Editor · Recovery
```

## Key Properties

- **Real integration**: Every app operation goes through CELLKERNEL IPC.
- **Real data**: Process list from psutil, hardware from /proc + /sys, filesystem from OS, network from sockets.
- **Security**: Capability enforcement, sandboxed app installs, HMAC-signed manifests, audit logging.
- **i18n**: 13 languages with RTL support (Arabic).
- **Themes**: Light / Dark / Auto with 6 accent colors and 6 wallpapers.
- **Window management**: Drag, resize, snap, minimize, maximize, virtual desktops, keyboard shortcuts.
