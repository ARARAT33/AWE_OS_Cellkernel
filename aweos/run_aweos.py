#!/usr/bin/env python3
"""AWEOS Desktop Launcher.

Starts the AWEOS desktop shell with the CELLKERNEL runtime.
Usage: python run_aweos.py [--host 0.0.0.0] [--port 5173] [--config PATH]
"""
import argparse
import sys
import os

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from aweos.desktop.server import create_app


def main():
    parser = argparse.ArgumentParser(description="AWEOS Desktop — Powered by CELLKERNEL")
    parser.add_argument("--host", default="0.0.0.0", help="Bind host (default: 0.0.0.0)")
    parser.add_argument("--port", type=int, default=5173, help="Bind port (default: 5173)")
    parser.add_argument("--config", default=None, help="Config file path")
    parser.add_argument("--debug", action="store_true", help="Debug mode")
    args = parser.parse_args()

    print(f"\n{'='*56}")
    print(f"  AWEOS Desktop — Powered by CELLKERNEL")
    print(f"  http://{args.host}:{args.port}")
    print(f"{'='*56}\n")

    app = create_app(args.config)
    app.run(host=args.host, port=args.port, debug=args.debug)


if __name__ == "__main__":
    main()
