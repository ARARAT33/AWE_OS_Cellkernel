"""AWEOS Desktop Shell — server.

Serves the AWEOS desktop as a web application. Every UI interaction calls
CELLKERNEL services through the IPC bus — the desktop is a pure rendering layer
over the kernel, nothing is faked.
"""
from __future__ import annotations

import json
import os
import time
from typing import Optional

from flask import Flask, jsonify, request, send_from_directory

from ..runtime import bootstrap
from ..i18n.translate import translator

STATIC_DIR = os.path.join(os.path.dirname(__file__), "static")


def create_app(config_path: Optional[str] = None):
    kernel, apps = bootstrap(config_path)
    app = Flask(__name__, static_folder=STATIC_DIR, static_url_path="/static")
    app.config["KERNEL"] = kernel
    app.config["APPS"] = apps

    t = translator()

    # ------------------------------------------------------------------
    # Desktop shell
    # ------------------------------------------------------------------
    @app.route("/")
    def index():
        return send_from_directory(STATIC_DIR, "index.html")

    # ------------------------------------------------------------------
    # Kernel / system API
    # ------------------------------------------------------------------
    @app.route("/api/kernel/status")
    def kernel_status():
        return jsonify(kernel.status())

    @app.route("/api/kernel/events")
    def kernel_events():
        limit = request.args.get("limit", 50, type=int)
        return jsonify([e.to_dict() for e in kernel.events.recent(limit)])

    @app.route("/api/kernel/log")
    def kernel_log():
        limit = request.args.get("limit", 100, type=int)
        return jsonify([r.to_dict() for r in kernel.log.recent(limit)])

    @app.route("/api/kernel/recover", methods=["POST"])
    def kernel_recover():
        return jsonify(kernel.recover())

    @app.route("/api/kernel/shutdown", methods=["POST"])
    def kernel_shutdown():
        return jsonify(kernel.shutdown())

    # ------------------------------------------------------------------
    # i18n
    # ------------------------------------------------------------------
    @app.route("/api/i18n/strings")
    def i18n_strings():
        lang = request.args.get("lang")
        if lang:
            t.set_language(lang)
        return jsonify({"language": t.current, "rtl": t.rtl(), "strings": t.all()})

    @app.route("/api/i18n/languages")
    def i18n_languages():
        return jsonify(t.language_info())

    # ------------------------------------------------------------------
    # Apps API
    # ------------------------------------------------------------------
    @app.route("/api/apps/list")
    def apps_list():
        return jsonify(kernel.ipc.request("apps", "list", {}))

    @app.route("/api/apps/<app_key>/<method>", methods=["GET", "POST"])
    def apps_invoke(app_key, method):
        params = {}
        if request.method == "POST":
            params = request.get_json(force=True, silent=True) or {}
        else:
            params = request.args.to_dict()
        try:
            result = kernel.ipc.request("apps", "invoke",
                                        {"app_key": app_key, "method": method,
                                         "params": params})
            return jsonify({"ok": True, "result": result})
        except Exception as exc:
            return jsonify({"ok": False, "error": str(exc)}), 400

    # ------------------------------------------------------------------
    # Window Manager API
    # ------------------------------------------------------------------
    wm_route = "/api/wm"

    @app.route(f"{wm_route}/windows")
    def wm_windows():
        wm = kernel.get_service("windowmanager")
        return jsonify(wm.all_windows())

    @app.route(f"{wm_route}/create", methods=["POST"])
    def wm_create():
        d = request.get_json(force=True, silent=True) or {}
        wm = kernel.get_service("windowmanager")
        w = wm.create_window(d.get("app_id", "system"), d.get("title", "Window"),
                             d.get("x", 60), d.get("y", 60),
                             d.get("width", 880), d.get("height", 560))
        return jsonify(w.to_dict())

    @app.route(f"{wm_route}/<int:wid>/<action>", methods=["POST"])
    def wm_action(wid, action):
        wm = kernel.get_service("windowmanager")
        d = request.get_json(force=True, silent=True) or {}
        fn = {"close": wm.close_window, "focus": wm.focus,
              "minimize": wm.minimize, "maximize": wm.maximize,
              "restore": wm.restore, "fullscreen": wm.toggle_fullscreen}.get(action)
        if fn:
            return jsonify({"ok": fn(wid)})
        if action == "move":
            return jsonify({"ok": wm.move(wid, d.get("x", 0), d.get("y", 0))})
        if action == "resize":
            return jsonify({"ok": wm.resize(wid, d.get("width", 800), d.get("height", 600))})
        if action == "snap":
            return jsonify({"ok": wm.snap(wid, d.get("side", "left"))})
        return jsonify({"error": f"unknown action {action}"}), 400

    @app.route(f"{wm_route}/shortcut", methods=["POST"])
    def wm_shortcut():
        d = request.get_json(force=True, silent=True) or {}
        wm = kernel.get_service("windowmanager")
        return jsonify(wm.handle_shortcut(d.get("key", "")) or {"action": "none"})

    @app.route(f"{wm_route}/desktops", methods=["GET", "POST"])
    def wm_desktops():
        wm = kernel.get_service("windowmanager")
        if request.method == "POST":
            d = request.get_json(force=True, silent=True) or {}
            wm.switch_desktop(d.get("desktop", 0))
        return jsonify({"current": wm.current_desktop, "count": wm.desktop_count,
                        "windows": wm.windows_on()})

    # ------------------------------------------------------------------
    # Settings API
    # ------------------------------------------------------------------
    @app.route("/api/settings", methods=["GET", "POST"])
    def settings():
        svc = kernel.get_service("settings")
        if request.method == "POST":
            d = request.get_json(force=True, silent=True) or {}
            try:
                return jsonify({"ok": True, "config": svc.set(d["key"], d["value"])})
            except Exception as exc:
                return jsonify({"ok": False, "error": str(exc)}), 400
        return jsonify(svc.snapshot())

    # ------------------------------------------------------------------
    # Notifications API
    # ------------------------------------------------------------------
    @app.route("/api/notifications")
    def notifications():
        svc = kernel.get_service("notifications")
        unread = request.args.get("unread", "0") == "1"
        return jsonify(svc.list(unread_only=unread))

    @app.route("/api/notifications/clear", methods=["POST"])
    def notifications_clear():
        return jsonify({"cleared": kernel.get_service("notifications").clear()})

    # ------------------------------------------------------------------
    # Security API
    # ------------------------------------------------------------------
    @app.route("/api/security/status")
    def security_status():
        return jsonify(kernel.security.status())

    @app.route("/api/security/audit")
    def security_audit():
        return jsonify(kernel.security.audit_log(request.args.get("limit", 100, type=int)))

    # ------------------------------------------------------------------
    # Network API
    # ------------------------------------------------------------------
    @app.route("/api/network/status")
    def network_status():
        return jsonify(kernel.get_service("network").status())

    @app.route("/api/network/ping", methods=["POST"])
    def network_ping():
        d = request.get_json(force=True, silent=True) or {}
        return jsonify(kernel.get_service("network").ping(d.get("host", "8.8.8.8"),
                                                          d.get("port", 80)))

    # ------------------------------------------------------------------
    # Server-Sent Events for live system event streaming
    # ------------------------------------------------------------------
    @app.route("/api/events/stream")
    def event_stream():
        import queue as _queue
        q: _queue.Queue = _queue.Queue(maxsize=200)

        def forward(ev):
            try:
                q.put_nowait(ev.to_dict())
            except Exception:
                pass

        unsub = kernel.events.subscribe_all(forward)

        def generate():
            try:
                # send initial state
                import json as _json
                yield f"data: {_json.dumps({'type': 'boot', 'kernel': kernel.status(), 'config': kernel.config.snapshot()})}\n\n"
                while True:
                    try:
                        ev = q.get(timeout=15)
                        yield f"data: {_json.dumps({'type': 'event', 'data': ev})}\n\n"
                    except _queue.Empty:
                        yield ": keepalive\n\n"
            except GeneratorExit:
                pass
            finally:
                unsub()

        from flask import Response
        return Response(generate(), mimetype="text/event-stream",
                        headers={"Cache-Control": "no-cache",
                                 "X-Accel-Buffering": "no"})

    return app
