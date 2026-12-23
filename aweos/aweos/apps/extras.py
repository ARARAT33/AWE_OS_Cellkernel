"""AWEOS built-in utility apps: Calculator, Text Editor, Recovery."""
from __future__ import annotations

import ast
import operator
import os
from typing import Dict, List, Optional

from . import App


class CalculatorApp(App):
    app_id = "com.awe.calc"
    name = "Calculator"
    icon = "calculator"
    category = "utilities"
    caps = []

    # Safe expression evaluator (no eval): AST-based arithmetic only.
    _OPS = {
        ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
        ast.Div: operator.truediv, ast.FloorDiv: operator.floordiv,
        ast.Mod: operator.mod, ast.Pow: operator.pow,
        ast.USub: operator.neg, ast.UAdd: operator.pos,
    }

    def evaluate(self, expression: str) -> Dict[str, object]:
        try:
            node = ast.parse(expression, mode="eval")
            value = self._eval_node(node.body)
            return {"ok": True, "result": value}
        except ZeroDivisionError:
            return {"ok": False, "error": "division by zero"}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def _eval_node(self, node):
        if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):
            return node.value
        if isinstance(node, ast.BinOp) and type(node.op) in self._OPS:
            return self._OPS[type(node.op)](self._eval_node(node.left),
                                            self._eval_node(node.right))
        if isinstance(node, ast.UnaryOp) and type(node.op) in self._OPS:
            return self._OPS[type(node.op)](self._eval_node(node.operand))
        raise ValueError("unsupported expression")


class TextEditorApp(App):
    app_id = "com.awe.texteditor"
    name = "Text Editor"
    icon = "file-text"
    category = "utilities"
    caps = ["cap.storage.mount"]

    def _fs(self):
        return self.kernel.get_service("filesystem")

    def open(self, path: str) -> dict:
        return self._fs().read_file(path)

    def save(self, path: str, text: str) -> dict:
        return self._fs().write_file(path, text)

    def list_dir(self, path: str) -> List[dict]:
        return self._fs().list_dir(path, include_hidden=True)


class RecoveryApp(App):
    app_id = "com.awe.recovery"
    name = "Recovery"
    icon = "life-buoy"
    category = "system"
    caps = ["cap.kernel.manage"]

    def diagnose(self) -> Dict[str, object]:
        k = self.kernel
        return {
            "kernel_state": k.state.value,
            "subsystems": k.status()["subsystems"],
            "service_health": (k.get_service("servicemanager").health()
                               if k.get_service("servicemanager") else {}),
            "memory": k.memory.stats(),
            "recent_errors": [r.to_dict() for r in k.log.recent(50, level="ERROR")],
        }

    def recover(self) -> Dict[str, str]:
        return self.kernel.recover()

    def rebuild_config(self) -> Dict[str, object]:
        errors = self.kernel.config.load()
        return {"ok": not errors, "errors": errors}

    def clear_caches(self) -> int:
        return self.kernel.memory.reclaim("transient")
