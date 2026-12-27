"""The report of bench/dense/run.sh (FEAT-0330, 19-dense-simd.md §10.3).

Reads the result lines of the programs (`impl= bench= size= calls= t_med=
t_min= t_max= t_half= flops= sum= kernel=`, integers but the names and
`t_half`, which is `none` when the first call count was enough) and writes
report.md and results.json: the conditions, the rows below the criterion
first, the rows whose time does not follow the calls, then one table of times
and one of ratios per benchmark. A ratio is `CirkaLang speed / other speed` =
other time / CirkaLang time (median per call). `t_med / t_half` is the time
of the calls over the time of half of them: about 2 when every call is
inside the timed region (19-dense-simd.md §10.3); it only reports. Two
versions whose checksums differ for one size are wrong results: the report
lists them first and the script exits with 2. Rows below the criterion or
outside the range of `t_med / t_half` never change the status. Standard
library only (`python3 -I`).
"""

import argparse
import json
import os
import sys

BENCHES = ["sgemm", "q4gemv", "dot", "axpy", "softmax", "rmsnorm"]
OTHERS = ["rust", "c", "rust-intrin", "naive"]
NAMES = {
    "cirka": "CirkaLang",
    "rust": "Rust",
    "c": "C",
    "rust-intrin": "rust-intrin",
    "naive": "naive",
}
# The criterion of FEAT-0330 (§10.3): these sizes against these versions.
CRITERION = {
    "sgemm": {"256", "512", "1024"},
    "q4gemv": {"4096x4096", "11008x4096"},
}
CRITERION_AGAINST = ["rust", "c"]
CRITERION_MIN = 0.9
INT_FIELDS = ["calls", "t_med", "t_min", "t_max", "flops", "sum"]
# The range of t_med / t_half that shows the time following the calls.
HALF_MIN = 1.6
HALF_MAX = 2.4


def parse(path):
    rows = []
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            line = line.strip()
            if not line:
                continue
            try:
                kv = dict(part.split("=", 1) for part in line.split())
                row = {k: kv[k] for k in ("impl", "bench", "size", "kernel")}
                for k in INT_FIELDS:
                    row[k] = int(kv[k])
                half = kv["t_half"]
                row["t_half"] = None if half == "none" else int(half)
            except (KeyError, ValueError) as e:
                raise SystemExit(f"report.py: {path}:{n}: bad line ({e}): {line}")
            if row["calls"] <= 0:
                raise SystemExit(f"report.py: {path}:{n}: no calls: {line}")
            calls = row["calls"]
            row["ns_med"] = row["t_med"] / calls
            row["ns_min"] = row["t_min"] / calls
            row["ns_max"] = row["t_max"] / calls
            # flops per ns is GFLOP/s.
            row["gflops"] = row["flops"] / row["ns_med"] if row["flops"] > 0 and row["ns_med"] > 0 else None
            h = row["t_half"]
            row["half_ratio"] = row["t_med"] / h if h else None
            rows.append(row)
    return rows


def size_key(size):
    try:
        return tuple(int(p) for p in size.split("x"))
    except ValueError:
        return (sys.maxsize, size)


def ns(v):
    return f"{v:.1f}" if v < 100000 else f"{v:.0f}"


def ratio_text(r):
    return "-" if r is None else f"{r:.3f}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--raw", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--cpu", default="unknown")
    ap.add_argument("--pinned", default="none")
    ap.add_argument("--rustc", default="")
    ap.add_argument("--rustflags", default="")
    ap.add_argument("--cc", default="")
    ap.add_argument("--cflags", default="")
    ap.add_argument("--skipped", default="")
    a = ap.parse_args()

    rows = parse(a.raw)
    if not rows:
        raise SystemExit(f"report.py: {a.raw} holds no result")
    by = {}
    for r in rows:
        by.setdefault((r["bench"], r["size"]), {})[r["impl"]] = r
    benches = [b for b in BENCHES if any(k[0] == b for k in by)]
    benches += sorted({k[0] for k in by} - set(BENCHES))
    kernels = sorted({r["kernel"] for r in rows if r["impl"] == "cirka"})

    ratios = []
    mismatches = []
    for (bench, size), impls in sorted(by.items(), key=lambda kv: (kv[0][0], size_key(kv[0][1]))):
        sums = {impl: r["sum"] for impl, r in impls.items()}
        if len(set(sums.values())) > 1:
            mismatches.append({"bench": bench, "size": size, "sums": sums})
        cirka = impls.get("cirka")
        for other in OTHERS:
            o = impls.get(other)
            if cirka is None or o is None:
                continue
            r = o["ns_med"] / cirka["ns_med"] if cirka["ns_med"] > 0 else None
            ratios.append({"bench": bench, "size": size, "against": other, "ratio": r})
    below = [
        x
        for x in ratios
        if x["size"] in CRITERION.get(x["bench"], set())
        and x["against"] in CRITERION_AGAINST
        and x["ratio"] is not None
        and x["ratio"] < CRITERION_MIN
    ]
    missing = [
        {"bench": b, "size": s, "against": o}
        for b, sizes in CRITERION.items()
        for s in sorted(sizes, key=size_key)
        for o in CRITERION_AGAINST
        if b in benches and not any(x["bench"] == b and x["size"] == s and x["against"] == o for x in ratios)
    ]

    # The rows whose time does not follow the calls, and those with no t_half.
    off = [
        r
        for r in rows
        if r["half_ratio"] is not None and not HALF_MIN <= r["half_ratio"] <= HALF_MAX
    ]
    unconfirmed = [r for r in rows if r["half_ratio"] is None]
    off.sort(key=lambda r: (BENCHES.index(r["bench"]) if r["bench"] in BENCHES else len(BENCHES), size_key(r["size"]), r["impl"]))

    conditions = {
        "threads": 1,
        "cpu": a.cpu,
        "pinned_cpu": a.pinned,
        "cirka_kernel_path": kernels,
        "rustc": a.rustc,
        "rustflags": a.rustflags,
        "cc": a.cc,
        "cflags": a.cflags,
        "cirka": "cirka build -O2",
        "measure": "calls doubled until one measurement takes 0.2 s; 5 measurements; median, min, max",
        "skipped": a.skipped.split(),
    }
    for r in rows:
        r["cpu"] = a.cpu
    os.makedirs(a.out, exist_ok=True)
    with open(os.path.join(a.out, "results.json"), "w", encoding="utf-8") as f:
        json.dump(
            {
                "conditions": conditions,
                "criterion": {"min": CRITERION_MIN, "against": CRITERION_AGAINST, "sizes": {k: sorted(v, key=size_key) for k, v in CRITERION.items()}},
                "mismatches": mismatches,
                "below_criterion": below,
                "half_ratio_range": [HALF_MIN, HALF_MAX],
                "half_ratio_outside": [{k: r[k] for k in ("impl", "bench", "size", "calls", "t_med", "t_half", "half_ratio")} for r in off],
                "half_ratio_unconfirmed": [{k: r[k] for k in ("impl", "bench", "size", "calls", "t_med")} for r in unconfirmed],
                "criterion_missing": missing,
                "rows": rows,
                "ratios": ratios,
            },
            f,
            indent=2,
        )
        f.write("\n")

    md = ["# Dense kernel benchmarks (FEAT-0330)", ""]
    md.append(f"- Threads: 1 (every version; pinned to processor {a.pinned} with `taskset -c`)" if a.pinned != "none" else "- Threads: 1 (every version; not pinned: no `taskset`)")
    md.append(f"- CPU: {a.cpu}")
    md.append(f"- CirkaLang kernels (`kernelPath`): {', '.join(kernels) or '-'}; built with `cirka build -O2`")
    md.append(f"- Rust: {a.rustc}, `rustc {a.rustflags}` (x86-64-v3: AVX2 and FMA)")
    md.append(f"- C: {a.cc}, `{a.cflags}` (x86-64-v3: AVX2 and FMA; `-ffp-contract=on`)")
    md.append("- FMA: rustc does not fuse `a * b + c`, so the plain Rust versions round the product and the sum separately; the C versions are fused inside one expression (`-ffp-contract=on`), and the CirkaLang AVX2 kernels use FMA. Part of a win over Rust may be FMA.")
    md.append("- Measuring: the calls are doubled until one measurement takes at least 0.2 s, then 5 measurements; ns per call as median (min-max); the checksum of the output is computed after the clock stops")
    md.append(f"- t_half: the time of the last measurement that took less than 0.2 s, that is of half the calls; `t_med / t_half` outside {HALF_MIN}-{HALF_MAX} is listed below. It is a single measurement that may include cold caches, so a row outside the range is not necessarily an error")
    md.append("- Ratio: CirkaLang speed / other speed (above 1: CirkaLang is faster)")
    if a.skipped.split():
        md.append(f"- Not measured (no AVX2 and FMA): {', '.join(a.skipped.split())}")
    md.append("")
    if mismatches:
        md += ["## Checksum mismatches (wrong results)", "", "| bench | size | checksums |", "|---|---|---|"]
        for m in mismatches:
            sums = ", ".join(f"{NAMES.get(k, k)} {v}" for k, v in sorted(m["sums"].items()))
            md.append(f"| {m['bench']} | {m['size']} | {sums} |")
        md.append("")
    md += [f"## Below the criterion (ratio < {CRITERION_MIN} against Rust or C)", ""]
    if below:
        md += ["| bench | size | against | ratio |", "|---|---|---|---:|"]
        for x in below:
            md.append(f"| {x['bench']} | {x['size']} | {NAMES[x['against']]} | {ratio_text(x['ratio'])} |")
    else:
        md.append("None.")
    if missing:
        md.append("")
        md.append("Not measured: " + ", ".join(f"{x['bench']} {x['size']} against {NAMES[x['against']]}" for x in missing))
    md.append("")
    md += [f"## Time and calls (t_med / t_half outside {HALF_MIN}-{HALF_MAX})", ""]
    if off:
        md += ["| bench | size | version | calls | t_med (ns) | t_half (ns) | t_med / t_half |", "|---|---|---|---:|---:|---:|---:|"]
        for r in off:
            md.append(f"| {r['bench']} | {r['size']} | {NAMES.get(r['impl'], r['impl'])} | {r['calls']} | {r['t_med']} | {r['t_half']} | {r['half_ratio']:.2f} |")
    else:
        md.append("None.")
    if unconfirmed:
        md += ["", "No t_half (the first call count took 0.2 s): proportionality not confirmed (比例は未確認): " + ", ".join(f"{r['bench']} {r['size']} {NAMES.get(r['impl'], r['impl'])}" for r in unconfirmed)]
    md.append("")
    for bench in benches:
        sizes = sorted({s for (b, s) in by if b == bench}, key=size_key)
        md += [f"## {bench}", ""]
        md += ["| size | version | kernel | calls | ns/call median (min-max) | GFLOP/s | t_med / t_half | checksum |", "|---|---|---|---:|---:|---:|---:|---:|"]
        for s in sizes:
            impls = by[(bench, s)]
            for impl in ["cirka"] + OTHERS + sorted(set(impls) - {"cirka", *OTHERS}):
                r = impls.get(impl)
                if r is None:
                    continue
                g = "-" if r["gflops"] is None else f"{r['gflops']:.2f}"
                spread = f"{ns(r['ns_med'])} ({ns(r['ns_min'])}-{ns(r['ns_max'])})"
                h = "-" if r["half_ratio"] is None else f"{r['half_ratio']:.2f}"
                md.append(f"| {s} | {NAMES.get(impl, impl)} | {r['kernel']} | {r['calls']} | {spread} | {g} | {h} | {r['sum']} |")
        md += ["", "| size | vs Rust | vs C | vs rust-intrin | vs naive |", "|---|---:|---:|---:|---:|"]
        for s in sizes:
            cells = []
            for other in OTHERS:
                x = next((x for x in ratios if x["bench"] == bench and x["size"] == s and x["against"] == other), None)
                cells.append(ratio_text(x["ratio"] if x else None))
            md.append(f"| {s} | " + " | ".join(cells) + " |")
        md.append("")
    with open(os.path.join(a.out, "report.md"), "w", encoding="utf-8") as f:
        f.write("\n".join(md))

    if mismatches:
        for m in mismatches:
            print(f"report.py: checksums differ for {m['bench']} {m['size']}: {m['sums']}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
