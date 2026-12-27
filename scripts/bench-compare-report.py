#!/usr/bin/env python3
"""The report of scripts/bench-compare.sh (FEAT-1046, 10-testing.md §6.4).

    python3 -I scripts/bench-compare-report.py RES_DIR OUT_DIR \\
        --base SHA --head SHA [--wall-flag 1.05] [--ir-flag 1.01] \\
        [--compile COMPILE_DIR]

RES_DIR holds one directory per measured program, `<name>.<impl>`, with
the files the script writes:

    state       built | ok | no-base | build-failed | mismatch | run-failed
                | too-slow
    detail      what went wrong, one line
    name impl   the program and its implementation (cirka, cirka-direct,
                achc-own, achc-plain)
    args_wall   the arguments of the wall-clock runs
    args_cg     the arguments of the callgrind runs
    pass1.json  hyperfine, `base` then `head`; pass2.json: `head` then `base`
    wall        ok | skipped: <why>
    ir_base ir_head   the callgrind instruction counts (several, space
                separated, for a noisy program), or timeout | error
    ir_noisy    present for a noisy program: the number of runs per side
    cg          ok | timeout | skipped | error
    kind        `http`: the program is the HTTP server, with `rounds.tsv`
                (tree, round, requests/s, p99 in microseconds); the odd
                rounds are the pass in which the base ran first

and writes report.md and report.json to OUT_DIR, one summary line per
program to standard output, and exits 1 when a program did not build, printed
something else, failed to run, or a tool failed; 0 otherwise. A slowdown is
only flagged:

  wall-clock   `slow`   the ratio head / base of the pooled medians is above
                        the flag (default 1.05) and so is the ratio of each
                        of the two passes: the slowdown is outside the
                        spread between the passes
               `noisy`  the ratio is above the flag but a pass is not
  instructions `slow`   the ratio is above the flag (default 1.01). A program
                        marked noisy (`ir_noisy`, from bench/<name>/ir.noisy:
                        its threads hand work over, so the count moves from
                        run to run) is measured several times on each side
                        and is `slow` only when the lowest head count is
                        above the highest base count times the flag; its
                        ranges overlapping, or being closer than the flag,
                        is not a slowdown (BUG-0205)

With --compile, COMPILE_DIR holds the compile times of the script's step 8
(BUG-0069): inputs.tsv (input, what it is) and results.tsv (input, tree,
run, milliseconds, maximum RSS in KiB or empty, state). They are appended
to report.md under their own heading, after the summary, and to
report.json as `compile_time`. They are never flagged and never fail the
run.

Standard library only.
"""

import argparse
import json
import os
import statistics
import sys

FAILED_STATES = ("build-failed", "mismatch", "run-failed")


def read(path, default=""):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read().strip()
    except OSError:
        return default


def hyperfine_times(path):
    """{'base': [seconds], 'head': [seconds]} of one hyperfine export."""
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    return {r["command"]: [float(t) for t in r["times"]] for r in data["results"]}


def wall_from_hyperfine(res):
    passes = []
    for name in ("pass1.json", "pass2.json"):
        p = os.path.join(res, name)
        if not os.path.exists(p):
            return None
        passes.append(hyperfine_times(p))
    return passes


def wall_from_http(res):
    """The time of a request (microseconds) in each round; the odd rounds
    are one pass, the even rounds the other."""
    passes = [{"base": [], "head": []}, {"base": [], "head": []}]
    for line in read(os.path.join(res, "rounds.tsv")).splitlines():
        tree, rnd, rps, _p99 = line.split("\t")
        if float(rps) <= 0:
            continue
        # Seconds per request, so that every program has a time.
        passes[0 if int(rnd) % 2 else 1][tree].append(1.0 / float(rps))
    if not all(passes[0].values()) or not all(passes[1].values()):
        return None
    return passes


def wall_entry(passes, flag, unit_scale):
    base = [t for p in passes for t in p["base"]]
    head = [t for p in passes for t in p["head"]]
    ratio = statistics.median(head) / statistics.median(base)
    per_pass = [
        statistics.median(p["head"]) / statistics.median(p["base"]) for p in passes
    ]
    if ratio > flag and min(per_pass) > flag:
        verdict = "slow"
    elif ratio > flag:
        verdict = "noisy"
    else:
        verdict = None
    return {
        "base": statistics.median(base) * unit_scale,
        "head": statistics.median(head) * unit_scale,
        "ratio": ratio,
        "pass_ratios": per_pass,
        "spread": [min(per_pass), max(per_pass)],
        "runs": [len(base), len(head)],
        "flag": verdict,
    }


def ir_entry(bs, hs, noisy, ir_flag):
    """The instruction counts of one program: BS and HS are the counts of the
    base and the head (one each, or several for a noisy program).

    Unmarked: `slow` when head / base is above IR_FLAG. Noisy: `slow` when
    the lowest head count is above the highest base count times IR_FLAG."""
    b, h = statistics.median(bs), statistics.median(hs)
    ratio = h / b if b else float("inf")
    if noisy:
        slow = min(hs) > max(bs) * ir_flag
    else:
        slow = ratio > ir_flag
    return {
        "base": int(b),
        "head": int(h),
        "ratio": ratio,
        "noisy": noisy,
        "base_range": [min(bs), max(bs)],
        "head_range": [min(hs), max(hs)],
        "runs": [len(bs), len(hs)],
        "flag": "slow" if slow else None,
    }


def program(res, label, wall_flag, ir_flag):
    entry = {
        "label": label,
        "name": read(os.path.join(res, "name"), label.split(".")[0]),
        "impl": read(os.path.join(res, "impl"), label.split(".")[-1]),
        "state": read(os.path.join(res, "state"), "unknown"),
        "detail": read(os.path.join(res, "detail")),
        "args": read(os.path.join(res, "args_wall")),
        "args_ir": read(os.path.join(res, "args_cg")),
        "wall": None,
        "ir": None,
        "failed": False,
    }
    if entry["state"] in FAILED_STATES or entry["state"] in ("built", "unknown"):
        # `built` means the script stopped before comparing the output.
        entry["failed"] = True
        return entry
    if entry["state"] != "ok":
        return entry
    http = read(os.path.join(res, "kind")) == "http"
    if http:
        passes = wall_from_http(res)
        unit = ("us/request", 1e6)
    else:
        passes = wall_from_hyperfine(res)
        unit = ("ms", 1e3)
    if passes is not None:
        entry["wall"] = wall_entry(passes, wall_flag, unit[1])
        entry["wall"]["unit"] = unit[0]
    else:
        entry["wall_note"] = read(os.path.join(res, "wall"), "not measured")
    cg = read(os.path.join(res, "cg"))
    if cg == "ok":
        bs = [int(x) for x in read(os.path.join(res, "ir_base")).split()]
        hs = [int(x) for x in read(os.path.join(res, "ir_head")).split()]
        noisy = os.path.exists(os.path.join(res, "ir_noisy"))
        entry["ir"] = ir_entry(bs, hs, noisy, ir_flag)
    elif cg:
        entry["ir_note"] = cg
        if cg == "error":
            entry["failed"] = True
            entry["detail"] = entry["detail"] or "callgrind failed"
    return entry


def fmt_ratio(x):
    return f"{x:.3f}"


def fmt_num(x):
    return f"{x:,.0f}" if x >= 100 else f"{x:,.2f}"


def summary_line(e):
    head = f"bench-compare: {e['label']:<28}"
    if e["failed"] or e["state"] != "ok":
        return f"{head} {e['state'].upper()}: {e['detail']}"
    w, i = e["wall"], e["ir"]
    parts = []
    if w:
        parts.append(
            f"wall {fmt_ratio(w['ratio'])} [{fmt_ratio(w['spread'][0])}-{fmt_ratio(w['spread'][1])}]"
            + (f" {w['flag'].upper()}" if w["flag"] else "")
        )
    else:
        parts.append(f"wall {e.get('wall_note', '-')}")
    if i:
        noisy = (
            f" [noisy {i['base_range'][0]:,}-{i['base_range'][1]:,} to "
            f"{i['head_range'][0]:,}-{i['head_range'][1]:,}]"
            if i["noisy"]
            else ""
        )
        parts.append(
            f"Ir {fmt_ratio(i['ratio'])}{noisy}" + (" SLOW" if i["flag"] else "")
        )
    else:
        parts.append(f"Ir {e.get('ir_note', '-')}")
    return f"{head} {'  '.join(parts)}"


def markdown(entries, base, head, wall_flag, ir_flag):
    out = [
        "## bench-compare",
        "",
        f"- base: `{base}`",
        f"- head: `{head}`",
        f"- flags: wall-clock ratio above {wall_flag:.2f} in both passes (`slow`), "
        f"above it in the pooled median only (`noisy`); instructions ratio above {ir_flag:.2f} "
        f"(a program marked `ir.noisy` is measured several times on each side: its base and "
        f"head Ir are the medians, shown with the ranges, and it is flagged only when the lowest "
        f"head count is above the highest base count times {ir_flag:.2f})",
        "- ratio = head / base; above 1 is slower. For `http-server` the time is "
        "microseconds per request (1 / requests per second).",
        "- instructions (Ir): callgrind on `args.small` with the system allocator "
        "(`CIRKA_ALLOC=system`); the head is the commit CI ran (on a lane branch, a "
        "commit with the same tree as the branch's head).",
        "",
        "| program | arguments | base | head | ratio | spread | base Ir | head Ir | Ir ratio | flag |",
        "|---|---|---:|---:|---:|---|---:|---:|---:|---|",
    ]
    for e in entries:
        label = f"`{e['label']}`"
        if e["state"] != "ok" or e["failed"]:
            out.append(
                f"| {label} | | | | | | | | | **{e['state']}**: {e['detail']} |"
            )
            continue
        w, i = e["wall"], e["ir"]
        flags = []
        if w and w["flag"]:
            flags.append(f"wall {w['flag']}")
        if i and i["flag"]:
            flags.append("Ir slow")
        if w:
            wall_cells = (
                f"{fmt_num(w['base'])} {w['unit']} | {fmt_num(w['head'])} {w['unit']} | "
                f"{fmt_ratio(w['ratio'])} | "
                f"{fmt_ratio(w['spread'][0])} to {fmt_ratio(w['spread'][1])}"
            )
        else:
            wall_cells = f"- | - | - | {e.get('wall_note', '-')}"
        if i:
            if i["noisy"]:
                ir_cells = (
                    f"{i['base']:,} (noisy: {i['base_range'][0]:,} to {i['base_range'][1]:,}) | "
                    f"{i['head']:,} (noisy: {i['head_range'][0]:,} to {i['head_range'][1]:,}) | "
                    f"{fmt_ratio(i['ratio'])}"
                )
            else:
                ir_cells = f"{i['base']:,} | {i['head']:,} | {fmt_ratio(i['ratio'])}"
        else:
            ir_cells = f"- | - | {e.get('ir_note', '-')}"
        args = e["args"] or "none"
        if e["args_ir"] and e["args_ir"] != e["args"]:
            args += f" (Ir: {e['args_ir']})"
        out.append(
            f"| {label} | {args} | {wall_cells} | {ir_cells} | {', '.join(flags) or '-'} |"
        )
    flagged = [
        e for e in entries
        if (e["wall"] and e["wall"]["flag"] == "slow") or (e["ir"] and e["ir"]["flag"])
    ]
    failed = [e for e in entries if e["failed"] or e["state"] in FAILED_STATES]
    others = [e for e in entries if e["state"] not in ("ok",) + FAILED_STATES]
    ratios = [e["wall"]["ratio"] for e in entries if e["wall"]]
    irs = [e["ir"]["ratio"] for e in entries if e["ir"]]
    out += ["", "### Summary", ""]
    out.append(f"- programs: {len(entries)}, compared: {sum(1 for e in entries if e['wall'] or e['ir'])}")
    if ratios:
        gm = statistics.geometric_mean(ratios)
        out.append(f"- wall-clock: geometric mean of the ratios {gm:.3f}, worst {max(ratios):.3f}")
    if irs:
        gm = statistics.geometric_mean(irs)
        out.append(f"- instructions: geometric mean of the ratios {gm:.4f}, worst {max(irs):.4f}")
    noisy_rows = [e for e in entries if e["ir"] and e["ir"]["noisy"]]
    if noisy_rows:
        out.append(
            "- noisy instruction counts (ranges over several runs): "
            + ", ".join(f"`{e['label']}`" for e in noisy_rows)
        )
    if flagged:
        out.append("- flagged: " + ", ".join(f"`{e['label']}`" for e in flagged))
    else:
        out.append("- flagged: none")
    if failed:
        out.append("- **failed**: " + "; ".join(f"`{e['label']}` ({e['state']}: {e['detail']})" for e in failed))
    if others:
        out.append("- not compared: " + "; ".join(f"`{e['label']}` ({e['state']}: {e['detail']})" for e in others))
    out.append("")
    return "\n".join(out)


def compile_entries(inputs_tsv, results_tsv):
    """The compile times per input (the script's step 8): for each tree the
    median, lowest and highest milliseconds and the highest RSS of the runs
    that ended well, the states of the others, and the ratio head / base of
    the medians."""
    order, what = [], {}
    for line in inputs_tsv.splitlines():
        if not line.strip():
            continue
        name, _, desc = line.partition("\t")
        order.append(name)
        what[name] = desc
    runs = {}
    for line in results_tsv.splitlines():
        if not line.strip():
            continue
        cols = line.split("\t")
        if len(cols) != 6:
            continue
        name, tree, _run, ms, rss, state = cols
        if name not in what:
            order.append(name)
            what[name] = ""
        runs.setdefault((name, tree), []).append((ms, rss, state))
    entries = []
    for name in order:
        e = {"input": name, "what": what[name]}
        for tree in ("base", "head"):
            rs = runs.get((name, tree), [])
            ok = [r for r in rs if r[2] == "ok" and r[0].isdigit()]
            ms = [int(r[0]) for r in ok]
            rss = [int(r[1]) for r in ok if r[1].isdigit()]
            e[tree] = {
                "runs": len(rs),
                "ok": len(ok),
                "ms": ms,
                "median_ms": statistics.median(ms) if ms else None,
                "min_ms": min(ms) if ms else None,
                "max_ms": max(ms) if ms else None,
                "max_rss_kib": max(rss) if rss else None,
                "other_states": sorted({r[2] for r in rs if r[2] != "ok"}),
            }
        b, h = e["base"]["median_ms"], e["head"]["median_ms"]
        e["ratio"] = h / b if b and h is not None else None
        entries.append(e)
    return entries


def compile_markdown(entries):
    out = [
        "### Compile time (`cirka check`, BUG-0069)",
        "",
        "- generated v2 programs; each tree's release `cirka check --syntax=v2`, the trees "
        "alternating; time is the median of the runs that ended well (lowest to highest), "
        "RSS the highest of them (`/usr/bin/time`); ratio = head / base. Not flagged.",
        "",
        "| input | base | head | ratio | base max RSS | head max RSS | notes |",
        "|---|---:|---:|---:|---:|---:|---|",
    ]

    def time_cell(t):
        if t["median_ms"] is None:
            return "-"
        return (
            f"{t['median_ms'] / 1000:.2f} s ({t['min_ms'] / 1000:.2f} to "
            f"{t['max_ms'] / 1000:.2f}, {t['ok']} runs)"
        )

    def rss_cell(t):
        if t["max_rss_kib"] is None:
            return "-"
        return f"{t['max_rss_kib'] / 1024:.0f} MiB"

    for e in entries:
        notes = []
        for tree in ("base", "head"):
            if e[tree]["other_states"]:
                notes.append(f"{tree}: {', '.join(e[tree]['other_states'])}")
        ratio = fmt_ratio(e["ratio"]) if e["ratio"] is not None else "-"
        out.append(
            f"| `{e['input']}` ({e['what']}) | {time_cell(e['base'])} | {time_cell(e['head'])} | "
            f"{ratio} | {rss_cell(e['base'])} | {rss_cell(e['head'])} | {'; '.join(notes) or '-'} |"
        )
    out.append("")
    return "\n".join(out)


def self_test():
    """The flag rule of the instruction counts (BUG-0205); run by
    `python3 -I scripts/bench-compare-report.py --self-test`, from the Rust
    test `the_bench_report_ir_flag_rule_self_test` in tests/cross_build.rs."""
    flag = 1.01
    f = lambda bs, hs, noisy: ir_entry(bs, hs, noisy, flag)["flag"]
    # Unmarked: one count each, the ratio against the flag, as before.
    assert f([1000], [1011], False) == "slow"
    assert f([1000], [1010], False) is None
    assert f([1000], [900], False) is None
    # Marked, the ranges overlap: never flagged, whatever the medians say.
    assert f([55, 60, 56], [58, 57, 61], True) is None
    assert f([100, 100, 100], [100, 120, 130], True) is None
    # Marked, the head wholly above the base by more than the flag: flagged.
    assert f([1000, 1010, 1005], [1030, 1040, 1035], True) == "slow"
    # Marked, wholly above but within the flag (1010 * 1.01 = 1020.1): not.
    assert f([1000, 1010, 1005], [1020, 1025, 1030], True) is None
    # Marked, the head below the base: not flagged.
    assert f([1000, 1010, 1005], [900, 910, 905], True) is None
    # The same counts, unmarked, are judged by the medians.
    assert f([55_222_996], [58_451_317], False) == "slow"
    assert f([55_222_996, 59_915_580, 56_286_065], [58_451_317, 57_899_136, 58_869_134], True) is None
    e = ir_entry([1, 3, 2], [4, 6, 5], True, flag)
    assert e["base_range"] == [1, 3] and e["head_range"] == [4, 6] and e["runs"] == [3, 3]
    # The compile times: medians of the runs that ended well, the states of
    # the others, the ratio of the medians.
    c = compile_entries(
        "list-1000\tlist literal\nchain\tchain\n",
        "list-1000\tbase\t1\t500\t90000\tok\n"
        "list-1000\thead\t1\t600\t95000\tok\n"
        "list-1000\thead\t2\t700\t\tok\n"
        "list-1000\tbase\t2\t520\t91000\tok\n"
        "list-1000\tbase\t3\t510\t89000\tok\n"
        "list-1000\thead\t3\t650\t96000\tok\n"
        "chain\tbase\t1\t300000\t\ttimeout\n"
        "chain\tbase\t2\t\t\tskipped\n"
        "chain\thead\t1\t900\t80000\tok\n",
    )
    assert [e["input"] for e in c] == ["list-1000", "chain"]
    assert c[0]["base"]["median_ms"] == 510 and c[0]["head"]["median_ms"] == 650
    assert c[0]["base"]["max_rss_kib"] == 91000 and c[0]["head"]["max_rss_kib"] == 96000
    assert abs(c[0]["ratio"] - 650 / 510) < 1e-9
    assert c[1]["base"]["median_ms"] is None and c[1]["ratio"] is None
    assert c[1]["base"]["other_states"] == ["skipped", "timeout"]
    md = compile_markdown(c)
    assert "| `list-1000` (list literal) | 0.51 s (0.50 to 0.52, 3 runs) |" in md
    assert "base: skipped, timeout" in md
    print("bench-compare-report: self-test ok")
    return 0


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser()
    ap.add_argument("res")
    ap.add_argument("out")
    ap.add_argument("--base", default="")
    ap.add_argument("--head", default="")
    ap.add_argument("--wall-flag", type=float, default=1.05)
    ap.add_argument("--ir-flag", type=float, default=1.01)
    ap.add_argument("--compile", default="")
    a = ap.parse_args()
    labels = sorted(
        d for d in os.listdir(a.res) if os.path.isdir(os.path.join(a.res, d))
    )
    entries = [program(os.path.join(a.res, d), d, a.wall_flag, a.ir_flag) for d in labels]
    os.makedirs(a.out, exist_ok=True)
    md = markdown(entries, a.base, a.head, a.wall_flag, a.ir_flag)
    compile_time = None
    if a.compile:
        compile_time = compile_entries(
            read(os.path.join(a.compile, "inputs.tsv")),
            read(os.path.join(a.compile, "results.tsv")),
        )
        md += "\n" + compile_markdown(compile_time)
    with open(os.path.join(a.out, "report.md"), "w", encoding="utf-8") as f:
        f.write(md)
    doc = {
        "base": a.base,
        "head": a.head,
        "wall_flag": a.wall_flag,
        "ir_flag": a.ir_flag,
        "programs": entries,
    }
    if compile_time is not None:
        doc["compile_time"] = compile_time
    with open(os.path.join(a.out, "report.json"), "w", encoding="utf-8") as f:
        json.dump(doc, f, indent=2, sort_keys=True)
        f.write("\n")
    for e in entries:
        print(summary_line(e))
    failed = [e for e in entries if e["failed"] or e["state"] in FAILED_STATES]
    flagged = [
        e for e in entries
        if (e["wall"] and e["wall"]["flag"] == "slow") or (e["ir"] and e["ir"]["flag"])
    ]
    print(
        f"bench-compare: {len(entries)} programs, {len(flagged)} flagged, "
        f"{len(failed)} failed"
    )
    if not entries:
        print("bench-compare: no program was measured", file=sys.stderr)
        return 1
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
