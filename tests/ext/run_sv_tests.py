#!/usr/bin/env python3
"""Run the CHIPS Alliance sv-tests suite against Talos (measurement only).

The sv-tests checkout is NOT vendored; pass its path as the first argument or
via the SV_TESTS environment variable.  The semantics mirror sv-tests'
tools/runner + the Icarus/Verilator runners:

  * Metadata is read from the ":key: value" header lines of each test file.
  * Mode selection (first match wins): simulation, elaboration, parsing,
    preprocessing.  simulation -> `talos run`; elaboration/parsing ->
    `talos check`; preprocessing -> `talos preprocess`.
  * A test passes when (tool failed) == should_fail and the tool did not
    crash.  For simulation tests that must not fail, the output is
    additionally scanned for ":assert: <python expr>" lines, all of which must
    evaluate to true (sv-tests' logparser.parseLog).
  * Timeouts and crashes (panics, signals) always count as failures, even for
    should_fail tests (stricter than sv-tests, which treats a timeout as a
    tool failure).
  * `simvariants` run the simulation once per variant with +VARIANT.

Skipped (reported separately, never counted silently):
  * tests whose :compatible-runners: does not include "all" (tool specific),
  * tests with no source file Talos can read (.v/.sv/.vh/.svh) after filtering,
  * the "generated" tests (they need `make generate` in sv-tests and are
    not part of a plain checkout; pass --tests-dir to include a generated tree).

Output: a CSV (one row per test) and a summary printed to stdout.
"""
import argparse
import csv
import collections
import os
import re
import subprocess
import sys
import time
from multiprocessing import Pool

PARAMS = {
    "name", "tags", "description", "files", "incdirs", "top_module", "timeout",
    "type", "should_fail", "should_fail_because", "defines",
    "compatible-runners", "unsynthesizable", "results_group", "simvariants",
}
ALLOWED_EXT = {".v", ".sv", ".vh", ".svh"}
MODES = ["simulation", "simulation_without_run", "elaboration", "parsing",
         "preprocessing"]
# Modes Talos supports (simulation_without_run is treated as elaboration).
CTX = {}


def parse_meta(path):
    meta = {}
    with open(path, errors="ignore") as f:
        for line in f:
            m = re.search(r"^:([a-zA-Z_-]+):\s*(.+)", line)
            if not m:
                continue
            key = m.group(1).lower()
            if key in PARAMS or re.match(r"runner_.*_flags$", key):
                meta[key] = m.group(2)
    meta.setdefault("name", path)
    meta.setdefault("files", path)
    meta.setdefault("top_module", "")
    meta.setdefault("timeout", "30")
    meta.setdefault("type", "parsing elaboration")
    meta.setdefault("should_fail",
                    "1" if "should_fail_because" in meta else "0")
    if meta["should_fail"] == "0" and meta.get("should_fail_because"):
        meta["should_fail"] = "1"
    meta.setdefault("defines", "")
    meta.setdefault("tags", "")
    meta.setdefault("compatible-runners", "all")
    meta.setdefault("simvariants", "")
    return meta


def chapter_of(rel, tags):
    for t in tags.split():
        m = re.match(r"^(\d+)(\.\d+)*$", t)
        if m:
            return m.group(1)
    d = rel.split(os.sep)[0]
    return d.replace("chapter-", "") if d.startswith("chapter-") else d


def parse_log(out):
    """sv-tests logparser.parseLog: every ':assert: expr' must be true."""
    ok = True
    for line in out.split("\n"):
        m = re.search(r":([a-z]+):(.*)", line.strip())
        if m and m.group(1) == "assert":
            try:
                if not eval(m.group(2)):
                    ok = False
            except Exception:
                ok = False
    return ok


def first_error(out):
    out = out.replace(CTX.get("tests", "\0") + os.sep, "")
    lines = [l.strip() for l in out.splitlines() if l.strip()]
    for l in lines:
        if "panicked at" in l:
            return l[:200]
    for l in lines:
        if re.search(r"error|fatal|unsupported|not supported|cannot|unexpected",
                     l, re.I):
            return l[:200]
    return lines[0][:200] if lines else ""


def run_cmd(cmd, timeout, cwd):
    try:
        p = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, timeout=timeout)
        out = p.stdout.decode("utf-8", "ignore")
        rc = p.returncode
        if "panicked at" in out or rc == 101 or rc < 0 or rc >= 126:
            return "crash", rc, out
        return "done", rc, out
    except subprocess.TimeoutExpired as e:
        out = (e.stdout or b"").decode("utf-8", "ignore")
        return "timeout", None, out


def run_one(rel):
    c = CTX
    path = os.path.join(c["tests"], rel)
    meta = parse_meta(path)
    tags = meta["tags"]
    row = {"test": rel, "name": meta["name"], "chapter": chapter_of(rel, tags),
           "tags": tags, "type": meta["type"], "mode": "",
           "should_fail": meta["should_fail"], "result": "", "kind": "",
           "seconds": "0", "detail": ""}
    if meta["compatible-runners"].split() and \
            "all" not in meta["compatible-runners"].split():
        row.update(result="skip", kind="tool-specific test (compatible-runners)")
        return row
    feats = meta["type"].split()
    mode = next((m for m in MODES if m in feats), None)
    if mode is None:
        row.update(result="skip", kind="no supported test type")
        return row
    if mode == "simulation_without_run":
        mode = "elaboration"
    row["mode"] = mode

    files = [f if os.path.isabs(f) else os.path.join(c["tests"], f)
             for f in meta["files"].split()]
    incdirs = [os.path.join(c["tests"], d) for d in
               meta.get("incdirs", os.path.dirname(rel)).split()] \
        if "incdirs" in meta else [os.path.dirname(path)]
    # Library tags (UVM): prepend third-party files / include dirs.
    for tag in tags.split():
        lib = c["libs"].get(tag)
        if lib:
            files = [os.path.join(c["third_party"], p) for p in lib["files"]] + files
            incdirs = [os.path.join(c["third_party"], p) for p in lib["incdirs"]] + incdirs
            if not os.path.exists(files[0]):
                row.update(result="skip", kind="third-party library missing: " + tag)
                return row
    files = [f for f in files if os.path.splitext(f)[1] in ALLOWED_EXT]
    if not files:
        row.update(result="skip", kind="no Verilog/SV source files")
        return row

    common = [c["talos"]]
    args = []
    for d in incdirs:
        args += ["-I", d]
    for d in meta["defines"].split():
        args += ["-D", d]
    if "uvm" in tags.split():
        # Same as the sv-tests Verilator runner: no UVM DPI (no C library).
        args += ["-D", "UVM_NO_DPI"]
    if meta["top_module"] and mode != "preprocessing":
        args += ["-s", meta["top_module"]]
    if mode == "simulation":
        sub = ["run"]
    elif mode == "preprocessing":
        sub = ["preprocess"]
    else:
        sub = ["check"]
    variants = meta["simvariants"].split() if mode == "simulation" else []
    runs = [["+" + v] for v in variants] or [[]]

    tmo = c["uvm_timeout"] if "uvm" in tags.split() else c["timeout"]
    t0 = time.time()
    state, rc, out = "done", 0, ""
    all_out = []
    tool_failed = False
    sim_ok = True
    for extra in runs:
        cmd = common + sub + args + files + extra
        st, rc, o = run_cmd(cmd, tmo, c["tmp"])
        all_out.append(o)
        if st != "done":
            state = st
            break
        if rc != 0:
            tool_failed = True
        elif mode == "simulation" and not parse_log(o):
            sim_ok = False
    out = "\n".join(all_out)
    row["seconds"] = "%.2f" % (time.time() - t0)
    should_fail = meta["should_fail"] == "1"
    row["detail"] = first_error(out)
    if state == "timeout":
        row.update(result="timeout", kind="timeout")
    elif state == "crash":
        row.update(result="crash", kind="panic/crash")
    elif tool_failed != should_fail:
        row.update(result="fail",
                   kind="accepted invalid code" if should_fail
                   else "rejected valid code")
    elif not should_fail and not sim_ok:
        row.update(result="fail", kind="simulation :assert: failed")
        row["detail"] = next((l.strip() for l in out.splitlines()
                              if ":assert:" in l and not parse_log(l)),
                             "assert failed")[:200]
    else:
        row.update(result="pass")
        if should_fail:
            row["detail"] = ""
    return row


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("sv_tests", nargs="?", default=os.environ.get("SV_TESTS"),
                    help="sv-tests checkout (default: $SV_TESTS)")
    ap.add_argument("--talos", default="target/release/talos")
    ap.add_argument("--csv", default="sv_tests_results.csv")
    ap.add_argument("--timeout", type=int, default=20,
                    help="per-run timeout in seconds (default 20)")
    ap.add_argument("--uvm-timeout", type=int, default=60,
                    help="timeout for tests tagged 'uvm' (default 60)")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--tests-dir", help="tests directory (default <sv_tests>/tests)")
    ap.add_argument("--filter", help="regex on the test path (debugging)")
    a = ap.parse_args()
    if not a.sv_tests:
        ap.error("give the sv-tests path or set SV_TESTS")
    root = os.path.abspath(a.sv_tests)
    tests = os.path.abspath(a.tests_dir or os.path.join(root, "tests"))
    import json, tempfile
    libs = {}
    lj = os.path.join(root, "conf", "runners", "libs.json")
    if os.path.exists(lj):
        libs = json.load(open(lj))
    CTX.update(tests=tests, libs=libs, talos=os.path.abspath(a.talos),
               third_party=os.path.join(root, "third_party"),
               timeout=a.timeout, uvm_timeout=a.uvm_timeout,
               tmp=tempfile.mkdtemp(prefix="svtests-"))
    rels = []
    for d, _, fs in os.walk(tests):
        for f in fs:
            if os.path.splitext(f)[1] in (".sv", ".v"):
                rels.append(os.path.relpath(os.path.join(d, f), tests))
    rels.sort()
    if a.filter:
        rels = [r for r in rels if re.search(a.filter, r)]
    with Pool(a.jobs) as p:
        rows = p.map(run_one, rels, chunksize=1)
    cols = ["test", "name", "chapter", "tags", "type", "mode", "should_fail",
            "result", "kind", "seconds", "detail"]
    with open(a.csv, "w", newline="") as f:
        w = csv.DictWriter(f, cols)
        w.writeheader()
        w.writerows(rows)

    cnt = collections.Counter(r["result"] for r in rows)
    ran = len(rows) - cnt["skip"]
    print("total=%d ran=%d pass=%d fail=%d timeout=%d crash=%d skipped=%d"
          % (len(rows), ran, cnt["pass"], cnt["fail"], cnt["timeout"],
             cnt["crash"], cnt["skip"]))
    if ran:
        print("pass rate (of ran): %.1f%%" % (100.0 * cnt["pass"] / ran))
    print("\nskipped by reason:")
    for k, v in collections.Counter(r["kind"] for r in rows
                                    if r["result"] == "skip").most_common():
        print("  %5d  %s" % (v, k))
    print("\nper chapter:")
    ch = collections.defaultdict(collections.Counter)
    for r in rows:
        if r["result"] != "skip":
            ch[r["chapter"]][r["result"]] += 1
    key = lambda s: (0, int(s)) if s.isdigit() else (1, s)
    print("  %-14s %5s %5s %5s  %s" % ("chapter", "ran", "pass", "fail+", "rate"))
    for k in sorted(ch, key=key):
        n = sum(ch[k].values())
        print("  %-14s %5d %5d %5d  %.1f%%" % (k, n, ch[k]["pass"],
                                               n - ch[k]["pass"],
                                               100.0 * ch[k]["pass"] / n))
    print("\nfailure kinds:")
    for k, v in collections.Counter(r["kind"] for r in rows
                                    if r["result"] in ("fail", "timeout", "crash")
                                    ).most_common():
        print("  %5d  %s" % (v, k))
    print("\ncrashes:")
    for r in rows:
        if r["result"] == "crash":
            print("  %s: %s" % (r["test"], r["detail"]))


if __name__ == "__main__":
    main()
