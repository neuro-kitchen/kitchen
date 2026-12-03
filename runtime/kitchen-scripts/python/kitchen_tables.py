"""Tables as the app hands them to Python: a column is a memory-mapped Arrow file, read-only, not
copied, and never the raw file. Used by the Console and by the worker.

A column is ``{"file": path, "values": [start, length], "offsets": [start, length] or null}``, the
places in bytes: numbers are little-endian ``f8``, text is UTF-8 with ``i8`` offsets (rows + 1).
"""

import csv
import mmap


def _part(file, place):
    start, length = place
    if length == 0:
        return memoryview(b"")
    with open(file, "rb") as f:
        return memoryview(mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ))[start : start + length]


class Table:
    """A table of the app, read-only. ``t["column"]``, ``t.columns``, ``t.polars()``, ``t.pandas()``."""

    def __init__(self, name, rows, columns, ask):
        self.__dict__.update(_name=name, _rows=rows, _kinds=columns, _ask=ask, _places={}, _data={}, _frame=None)

    @property
    def columns(self):
        return list(self._kinds)

    @property
    def shape(self):
        return (self._rows, len(self._kinds))

    def __len__(self):
        return self._rows

    def __iter__(self):
        return iter(self._kinds)

    def _place(self, name):
        if name not in self._kinds:
            raise KeyError(f"{self._name} has no column {name!r} (it has {', '.join(self._kinds)})")
        if name not in self._places:
            self._places[name] = self._ask(name)
        return self._places[name]

    def column(self, name):
        place = self._place(name)
        if name not in self._data:
            raw = _part(place["file"], place["values"])
            if self._kinds[name] == "number":
                try:
                    import numpy as np

                    value = np.frombuffer(raw, dtype="<f8")
                except ImportError:
                    value = raw.cast("d") if len(raw) else raw
            else:
                at = _part(place["file"], place["offsets"])
                at = at.cast("q") if len(at) else at
                value = [bytes(raw[at[i] : at[i + 1]]).decode() for i in range(self._rows)]
            self._data[name] = value
        return self._data[name]

    def polars(self):
        import polars as pl

        def series(c):
            s = pl.read_ipc(self._place(c)["file"], memory_map=True, rechunk=False).to_series(0)
            return s.alias(c)

        return pl.DataFrame([series(c) for c in self._kinds])

    def pandas(self):
        import pandas as pd

        return pd.DataFrame({c: self.column(c) for c in self._kinds}, copy=False)

    def frame(self):
        if self._frame is None:
            for make in (self.pandas, self.polars):
                try:
                    self.__dict__["_frame"] = make()
                    break
                except ImportError:
                    continue
            else:
                raise ImportError("this needs pandas or polars: add one to the project's Python")
        return self._frame

    def __getitem__(self, key):
        if isinstance(key, str):
            return self.column(key)
        return self.frame()[key]

    def __setitem__(self, key, value):
        raise TypeError(f"{self._name} is read-only: work on a copy, {self._name}.pandas() or {self._name}.polars()")

    def __setattr__(self, key, value):
        self[key] = value

    def __getattr__(self, name):
        if name.startswith("_"):
            raise AttributeError(name)
        return getattr(self.frame(), name)

    def __repr__(self):
        show, names = min(self._rows, 10), self.columns[:12]
        cells = [[str(self.column(c)[i]) for c in names] for i in range(show)]
        wide = [max([len(n)] + [len(r[j]) for r in cells]) for j, n in enumerate(names)]
        line = lambda r: "  ".join(v.rjust(w) for v, w in zip(r, wide))  # noqa: E731
        more = "" if len(names) == len(self._kinds) else f", {len(self._kinds) - len(names)} more columns"
        return "\n".join([line(names), *map(line, cells), f"[{self._rows} rows x {len(self._kinds)} columns{more}]"])


def is_table(value):
    """Whether ``value`` is written as a table."""
    if isinstance(value, Table) or hasattr(value, "write_csv") or hasattr(value, "to_csv"):
        return True
    return isinstance(value, list) and bool(value) and all(isinstance(r, dict) for r in value)


def write_table(value, stem, arrow=True):
    """Writes a table beside ``stem``; the file. Polars gives an Arrow file (types kept), the rest CSV."""
    if arrow and not isinstance(value, Table) and hasattr(value, "write_ipc"):
        value.write_ipc(stem + ".arrow")
        return stem + ".arrow"
    path = stem + ".csv"
    if isinstance(value, Table):
        with open(path, "w", newline="") as f:
            w = csv.writer(f)
            w.writerow(value.columns)
            w.writerows(zip(*(value.column(c) for c in value.columns)))
    elif hasattr(value, "write_csv"):  # polars
        value.write_csv(path)
    elif hasattr(value, "to_csv"):  # pandas
        value.to_csv(path, index=False)
    else:
        rows = value if isinstance(value, list) else [dict(zip(value, r)) for r in zip(*value.values())]
        names = list(value) if isinstance(value, dict) else list(dict.fromkeys(k for r in rows for k in r))
        with open(path, "w", newline="") as f:
            w = csv.DictWriter(f, fieldnames=names)
            w.writeheader()
            w.writerows(rows)
    return path


def read_columns(name, manifest):
    """The table of a ``columns`` manifest: a polars or pandas data frame when one is there, else a
    :class:`Table`."""
    places = {c["name"]: c for c in manifest["columns"]}
    t = Table(name, manifest["rows"], {n: c["kind"] for n, c in places.items()}, places.__getitem__)
    for make in (t.polars, t.pandas):
        try:
            return make()
        except ImportError:
            continue
    return t
