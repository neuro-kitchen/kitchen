"""The Console's Python: one process kept alive, so what a cell makes is there for the next one.

JSON lines. In: ``{"code": ..., "vars": {name: {"rows": n, "columns": {column: "number"|"text"}}}}``.
Out: ``{"need": {"var": ..., "column": ...}}`` (the app answers with the column's files), then
``{"done": true, "ok": ..., "stdout": ..., "error": ..., "vars": [...], "sent": [...]}``.

The app's tables are there by name. A column is mapped from its file when first used: read-only, not
copied, and never the raw file.
"""

import ast
import functools
import io
import json
import os
import sys
import time
import traceback

from kitchen_tables import Table, write_table

_out = os.fdopen(os.dup(1), "w", buffering=1)
os.dup2(2, 1)  # what a library prints below Python does not mix with the answers
# The app's lines come on a channel of their own: a cell's `input()`, or a program it starts, reads
# nothing (end of file) instead of taking one
_in = os.fdopen(os.dup(0), "r", encoding="utf-8")
_nothing = os.open(os.devnull, os.O_RDONLY)
os.dup2(_nothing, 0)
os.close(_nothing)
sys.stdin = sys.__stdin__ = open(0, "r", encoding="utf-8", closefd=False)
_dir = sys.argv[1]


def _say(value):
    _out.write(json.dumps(value) + "\n")
    _out.flush()


def _ask(var, column):
    _say({"need": {"var": var, "column": column}})
    reply = json.loads(_in.readline())
    if "error" in reply:
        raise RuntimeError(reply["error"])
    return reply


_sent = []


def send(value, name):
    """Hands a table to the app under ``name`` (a new table: raw stays as it is)."""
    path = write_table(value, os.path.join(_dir, f"sent-{time.time_ns()}"))
    _sent.append({"name": str(name), "file": path})


_space = {"__name__": "__console__", "send": send}
_tables = {}


def _shape(v):
    try:
        s = getattr(v, "shape", None)
        if isinstance(s, tuple):
            return " × ".join(map(str, s))
        return str(len(v)) if hasattr(v, "__len__") else str(v)[:40]
    except Exception:
        return ""


def _run(request):
    global _tables
    code = request["code"]
    offered = request["vars"]
    tree = ast.parse(code, "<console>")
    for name, d in offered.items():
        known = _tables.get(name)
        if known is None or known[0] != d:
            # A name the person gave to something else stays theirs
            if known is None and name in _space or known is not None and _space.get(name) is not known[1]:
                _tables[name] = (d, None)
                continue
            t = Table(name, d["rows"], d["columns"], functools.partial(_ask, name))
            _tables[name] = (d, t)
            _space[name] = t
    for name in [n for n in _tables if n not in offered]:
        if _space.get(name) is _tables.pop(name)[1]:
            _space.pop(name, None)
    last = None
    if tree.body and isinstance(tree.body[-1], ast.Expr):
        last = ast.Expression(tree.body.pop().value)
    exec(compile(tree, "<console>", "exec"), _space)
    if last is not None:
        value = eval(compile(last, "<console>", "eval"), _space)
        if value is not None:
            print(repr(value))
            _space["_"] = value


def _vars():
    import types

    mine = [t for _, t in _tables.values() if t is not None]
    out = []
    for k, v in _space.items():
        if k.startswith("_") or k == "send" or any(v is t for t in mine) or isinstance(v, (types.ModuleType, types.FunctionType, type)):
            continue
        out.append({"name": k, "type": type(v).__name__, "shape": _shape(v)})
    return out


for _line in _in:
    _text, _error, _sent[:] = io.StringIO(), None, []
    sys.stdout = sys.stderr = _text
    try:
        _run(json.loads(_line))
    except BaseException:  # noqa: BLE001
        # The person's own lines, not this file's
        kind, value, tb = sys.exc_info()
        while tb is not None and tb.tb_frame.f_code.co_filename == __file__:
            tb = tb.tb_next
        _error = "".join(traceback.format_exception(kind, value, tb))
    sys.stdout, sys.stderr = sys.__stdout__, sys.__stderr__
    _say({"done": True, "ok": _error is None, "stdout": _text.getvalue(), "error": _error, "vars": _vars(), "sent": list(_sent)})
