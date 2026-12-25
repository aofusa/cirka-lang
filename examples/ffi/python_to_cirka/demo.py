"""Python calls a CirkaLang shared library through ctypes (FEAT-1041,
docs/design/08-ffi.md section 10).

The library is the one of the c_to_cirka example. The environment says where
it is, with absolute paths:

    CIRKA_DEMO_LIB     the shared object (libdemo.so)
    CIRKA_DEMO_HEADER  the header that `cirka build --emit-header` wrote

Run it with `python3 -I demo.py` (-I ignores the environment of Python and
the current directory). The program prints what the exports return and exits
with 0 when every check holds and cirka_rt_shutdown reports success.
"""

import ctypes
import os
import re
import sys

LIB = os.environ["CIRKA_DEMO_LIB"]
HEADER = os.environ["CIRKA_DEMO_HEADER"]

failures = 0


def check(ok, what):
    global failures
    if not ok:
        print("check failed: " + what, file=sys.stderr)
        failures += 1


def header_layout(text, struct):
    """The numbers of the `_Static_assert` that the header states for
    `struct`: {"sizeof(struct S)": n, "_Alignof(struct S)": n,
    "offsetof(struct S, f)": n, ...}."""
    m = re.search(
        r'^_Static_assert\((.*?), "the layout of struct ' + struct + r'"\);',
        text,
        re.M,
    )
    if m is None:
        raise SystemExit("the header has no layout of struct " + struct)
    facts = {}
    for clause in m.group(1).split(" && "):
        what, value = clause.rsplit(" == ", 1)
        facts[what.strip()] = int(value)
    return facts


class Point(ctypes.Structure):
    """`struct Point` of the header."""

    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


# The layout that ctypes computes is the layout that the Cirka code uses.
with open(HEADER) as f:
    layout = header_layout(f.read(), "Point")
check(ctypes.sizeof(Point) == layout["sizeof(struct Point)"], "sizeof(Point)")
check(ctypes.alignment(Point) == layout["_Alignof(struct Point)"], "alignment(Point)")
check(Point.x.offset == layout["offsetof(struct Point, x)"], "offset of x")
check(Point.y.offset == layout["offsetof(struct Point, y)"], "offset of y")

lib = ctypes.CDLL(LIB)
c_int, c_int64, c_double = ctypes.c_int, ctypes.c_int64, ctypes.c_double
c_size_t, c_char_p, c_void_p = ctypes.c_size_t, ctypes.c_char_p, ctypes.c_void_p
double_p = ctypes.POINTER(c_double)

# Callbacks: a C function pointer is a CFUNCTYPE object. Keep them alive
# while C may call them.
APPLY = ctypes.CFUNCTYPE(c_int, c_int)
EACH = ctypes.CFUNCTYPE(None, c_void_p, c_double)

signatures = {
    "cirka_rt_init": ([], c_int),
    "cirka_rt_shutdown": ([], c_int),
    "demo_add": ([c_int64, c_int64], c_int64),
    "demo_mul": ([c_int, c_int], c_int),
    "demo_sum": ([double_p, c_size_t], c_double),
    "demo_scale": ([double_p, c_size_t, c_double], None),
    "demo_point_norm": ([ctypes.POINTER(Point)], c_double),
    "demo_point_scale": ([ctypes.POINTER(Point), c_double], None),
    "demo_point_add": ([Point, Point], Point),
    "demo_apply_twice": ([APPLY, c_int], c_int),
    "demo_each": ([double_p, c_size_t, EACH, c_void_p], None),
    "demo_greet": ([c_char_p, c_char_p, c_size_t], c_int),
}
for name, (argtypes, restype) in signatures.items():
    fn = getattr(lib, name)
    fn.argtypes = argtypes
    fn.restype = restype

if lib.cirka_rt_init() != 0:
    raise SystemExit("cirka_rt_init failed")

# Scalars.
print("demo_add(40, 2) = %d" % lib.demo_add(40, 2))
print("demo_mul(6, -7) = %d" % lib.demo_mul(6, -7))
check(lib.demo_add(40, 2) == 42 and lib.demo_mul(6, -7) == -42, "scalars")

# A C array of double.
xs = (c_double * 4)(1.5, 2.5, 3.0, 4.0)
print("demo_sum = %.3f" % lib.demo_sum(xs, len(xs)))
lib.demo_scale(xs, len(xs), 2.0)
print("scaled = %.3f %.3f %.3f %.3f" % tuple(xs))
check(list(xs) == [3.0, 5.0, 6.0, 8.0], "demo_scale")

# A struct by pointer and by value.
p = Point(3.0, 4.0)
print("demo_point_norm = %.3f" % lib.demo_point_norm(ctypes.byref(p)))
lib.demo_point_scale(ctypes.byref(p), 2.0)
print("point = (%.3f, %.3f)" % (p.x, p.y))
r = lib.demo_point_add(p, Point(0.5, -1.0))
print("demo_point_add = (%.3f, %.3f)" % (r.x, r.y))
check((r.x, r.y) == (6.5, 7.0), "demo_point_add")

# Callbacks, the second with a context pointer that comes back untouched.
triple = APPLY(lambda x: 3 * x)
print("demo_apply_twice(triple, 5) = %d" % lib.demo_apply_twice(triple, 5))
check(lib.demo_apply_twice(triple, 5) == 45, "demo_apply_twice")

total = c_double(0.0)


def accumulate(ctx, v):
    ctypes.cast(ctx, double_p)[0] += v


each = EACH(accumulate)
lib.demo_each(xs, len(xs), each, ctypes.cast(ctypes.pointer(total), c_void_p))
print("demo_each total = %.3f" % total.value)
check(total.value == 22.0, "demo_each")

# Bytes strings in, and the answer in a buffer of Python.
buf = ctypes.create_string_buffer(64)
n = lib.demo_greet(b"Python", buf, ctypes.sizeof(buf))
print('demo_greet = %d "%s"' % (n, buf.value.decode("ascii")))
check(n == 14 and buf.value == b"Hello, Python!", "demo_greet")

code = lib.cirka_rt_shutdown()
print("cirka_rt_shutdown = %d" % code)
sys.exit(0 if code == 0 and failures == 0 else 1)
