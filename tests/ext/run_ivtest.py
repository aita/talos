#!/usr/bin/env python3
"""Run the Icarus Verilog regression suite (ivtest) against Talos.

ivtest is GPL-licensed and is NOT vendored here: clone it somewhere outside
this repository and point the runner at it:

    git clone --depth 1 https://github.com/steveicarus/iverilog /path/to/iverilog
    python3 tests/ext/run_ivtest.py /path/to/iverilog/ivtest -o ivtest.csv

or set the IVTEST environment variable instead of passing the path.

The semantics mirror ivtest/vvp_reg.py + run_ivl.py (list: regress-vvp.list,
one vvp_tests/<name>.json per test):

  normal  compile + run; with a gold name the stdout must equal
          gold/<gold>-vvp-stdout.gold (a missing gold file means "empty
          output"); without a gold name some stdout line must be exactly
          PASSED.  A non-zero exit status is a failure.
  CE      compile error expected: pass iff the compiler (`talos check`)
          exits 1; fail if it accepts the design.
  EF      expected failure: like normal, but a non-zero exit status or a
          missing PASSED line counts as a pass.
  NI      not implemented in iverilog: skipped.

Only the simulator's stdout is compared against gold files.  The
iverilog-stderr / vvp-stderr / iverilog-stdout gold files hold iverilog's
own diagnostics, which Talos words differently, so they are ignored (this
is counted in the "gold_stdout_only" note column).

Skipped (result "skip", reason in the detail column): NI tests, tests with
VPI sources (need iverilog-vpi built modules), -E tests (iverilog
preprocessor output), tests that pass vvp options other than +plusargs.

With --iverilog the same list is run with iverilog + vvp instead of Talos;
this validates the runner itself.

Result values: pass, fail, timeout, crash (signal, exit >= 128 or a Rust
panic), skip.
"""
import argparse
import csv
import json
import multiprocessing
import os
import re
import shutil
import subprocess
import sys
import tempfile

TIMEOUT = 20
HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_TALOS = os.path.normpath(os.path.join(HERE, "..", "..", "target", "release", "talos"))


def read_list(path):
    """Return {name: json_path}; later entries override earlier ones."""
    out = {}
    with open(path, encoding="ascii") as fd:
        for line in fd:
            line = line.split("#", 1)[0].split()
            if len(line) >= 2:
                out[line[0]] = line[1]
    return out


def load_tests(ivtest, lists):
    tests = {}
    for lst in lists:
        tests.update(read_list(os.path.join(ivtest, lst)))
    res = []
    for name in sorted(tests):
        with open(os.path.join(ivtest, tests[name]), encoding="ascii") as fd:
            d = json.load(fd)
        res.append({
            "name": name,
            "type": d["type"],
            "source": os.path.join("ivltests", d["source"]),
            "args": list(d.get("iverilog-args", [])) + ["-D__ICARUS_UNSIZED__"],
            "gold": d.get("gold"),
            "vpi": bool(d.get("vpi-sources")),
            "vvp_args": list(d.get("vvp-args", [])),
            "vvp_ext": list(d.get("vvp-args-extended", [])),
        })
    return res


def map_flags(args):
    """Map iverilog flags to Talos options (iverilog spellings are aliases)."""
    out = []
    i = 0
    while i < len(args):
        a = args[i]
        if a == "-s" and i + 1 < len(args):
            out += ["-s", args[i + 1]]
            i += 1
        elif a in ("-S", "-u") or a.startswith(("-T", "-p")):
            pass  # synthesis / delay-selection / iverilog-internal: ignored
        else:
            out.append(a)  # -g*, -D, -I, -y, -W, ...
        i += 1
    return out


def run(cmd, cwd, timeout):
    """Return (status, rc, stdout, stderr); status is ok/timeout."""
    try:
        p = subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE,
                           stderr=subprocess.PIPE, timeout=timeout)
        return "ok", p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        return "timeout", None, e.stdout or b"", e.stderr or b""


def first_line(b, pat=None):
    for line in b.decode("latin-1").splitlines():
        if line.strip() and (pat is None or re.search(pat, line)):
            return line.strip()[:200]
    return ""


def diff_line(got, want):
    g = got.decode("latin-1").splitlines()
    w = want.decode("latin-1").splitlines()
    for n in range(max(len(g), len(w))):
        a = g[n] if n < len(g) else "<EOF>"
        b = w[n] if n < len(w) else "<EOF>"
        if a != b:
            return "line %d: got %r want %r" % (n + 1, a[:80], b[:80])
    return "differs"


def is_crash(rc, err):
    return rc is not None and (rc < 0 or rc >= 128 or b"panicked at" in err)


def categorize(r):
    """Heuristic root-cause bucket for a non-passing result (see README)."""
    d = r["detail"]
    if r["result"] == "crash":
        return "talos panic/crash"
    if r["result"] == "timeout":
        return "timeout"
    if d.startswith("CE accepted"):
        return "accepts code that should fail to compile"
    if d.startswith("rc="):
        m = d.lower()
        if "fatal" in m and "error at time" not in m and "unsupported" not in m:
            return "run-time $fatal/error from a self-checking test"
        if re.search(r"unsupported|not supported|not implemented", m):
            return "unsupported feature"
        if re.search(r"syntax error|unexpected|expected .*, got|bad parameter override", m):
            return "parse error"
        if re.search(r"`timescale|`begin_keywords|undefined macro|`include", m):
            return "preprocessor/directive error"
        if "error at time" in m:
            return "run-time error"
        return "elaboration error"
    if d.startswith("no PASSED"):
        return "wrong result (self-check printed FAILED)" if "FAILED" in d else "no PASSED/FAILED output"
    if d.startswith("line"):
        if "$finish" in d:
            return "output differs: $finish/vvp message"
        if re.search(r"WARNING:|ERROR:|ivltests/", d):
            return "output differs: diagnostic text"
        return "output differs from gold"
    return "other"


def run_test(job):
    t, ivtest, talos, use_iverilog = job
    name, typ = t["name"], t["type"]
    res = {"test": name, "type": typ, "flags": " ".join(t["args"]), "result": "", "category": "", "detail": ""}
    if typ == "NI":
        res.update(result="skip", detail="NI (not implemented in iverilog)")
        return res
    if t["vpi"]:
        res.update(result="skip", detail="needs iverilog-vpi module")
        return res
    if "-E" in t["args"]:
        res.update(result="skip", detail="-E (preprocessor output)")
        return res
    plus = [a for a in t["vvp_ext"] if a.startswith("+")]
    if t["vvp_args"] or len(plus) != len(t["vvp_ext"]):
        res.update(result="skip", detail="vvp-specific options")
        return res

    # Per-test scratch directory so that tests writing files do not race.
    # Everything from the ivtest directory is symlinked into it so relative
    # paths such as ivltests/foo.v and gold/ still resolve.
    tmp = tempfile.mkdtemp(prefix="ivt_")
    try:
        for ent in os.listdir(ivtest):
            if ent != "work":
                os.symlink(os.path.join(ivtest, ent), os.path.join(tmp, ent))
        os.mkdir(os.path.join(tmp, "work"))
        flags = t["args"]
        if use_iverilog:
            st, rc, out, err = run(["iverilog", "-o", "work/a.out"] + flags + [t["source"]], tmp, TIMEOUT)
            if st == "timeout":
                res.update(result="timeout", detail="compile")
                return res
            if typ == "CE":
                ok = rc != 0 and not is_crash(rc, err)
                res.update(result="pass" if ok else "fail",
                           detail="" if ok else "CE accepted")
                return res
            if rc != 0:
                res.update(result="fail", detail="compile: " + first_line(err))
                return res
            st, rc, out, err = run(["vvp", "work/a.out"] + plus, tmp, TIMEOUT)
        elif typ == "CE":
            st, rc, out, err = run([talos, "check"] + map_flags(flags) + [t["source"]], tmp, TIMEOUT)
            if st == "timeout":
                res.update(result="timeout")
            elif is_crash(rc, err):
                res.update(result="crash", detail=first_line(err, "panicked|overflowed") or "rc=%s" % rc)
            elif rc == 1:
                res.update(result="pass", detail=first_line(err))
            else:
                res.update(result="fail", detail="CE accepted (rc=%s)" % rc)
            return res
        else:
            st, rc, out, err = run([talos, "run"] + map_flags(flags) + [t["source"]] + plus, tmp, TIMEOUT)

        # Run finished (or timed out): judge like run_ivl.check_run_outputs.
        ef = typ == "EF"
        if st == "timeout":
            res.update(result="timeout", detail=first_line(err))
            return res
        if is_crash(rc, err):
            res.update(result="crash", detail=first_line(err, "panicked|overflowed") or "rc=%s" % rc)
            return res
        if rc != 0:
            res.update(result="pass" if ef else "fail",
                       detail=("EF " if ef else "") + "rc=%s: %s" % (rc, first_line(err) or first_line(out[-400:])))
            return res
        if t["gold"] is not None:
            gp = os.path.join(ivtest, "gold", t["gold"] + "-vvp-stdout.gold")
            want = open(gp, "rb").read() if os.path.exists(gp) else b""
            if out == want:
                res.update(result="pass")
            else:
                res.update(result="pass" if ef else "fail",
                           detail=diff_line(out, want) + " | stderr: " + first_line(err))
        else:
            if any(l == "PASSED" for l in out.decode("latin-1").splitlines()):
                res.update(result="pass")
            else:
                res.update(result="pass" if ef else "fail",
                           detail="no PASSED | stdout: %s | stderr: %s" % (first_line(out), first_line(err)))
        return res
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("ivtest", nargs="?", default=os.environ.get("IVTEST"),
                    help="path to the ivtest directory (default: $IVTEST)")
    ap.add_argument("-o", "--csv", default="ivtest.csv", help="CSV output file")
    ap.add_argument("--talos", default=os.environ.get("TALOS", DEFAULT_TALOS), help="talos binary")
    ap.add_argument("--iverilog", action="store_true", help="run real iverilog + vvp (baseline)")
    ap.add_argument("--list", action="append", default=None, help="list file(s) (default regress-vvp.list)")
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--filter", help="only tests whose name matches this regex")
    args = ap.parse_args()
    if not args.ivtest or not os.path.isdir(args.ivtest):
        ap.error("give the ivtest directory (argument or IVTEST)")
    ivtest = os.path.abspath(args.ivtest)
    talos = os.path.abspath(args.talos)
    tests = load_tests(ivtest, args.list or ["regress-vvp.list"])
    if args.filter:
        tests = [t for t in tests if re.search(args.filter, t["name"])]
    jobs = [(t, ivtest, talos, args.iverilog) for t in tests]
    with multiprocessing.Pool(args.jobs) as pool:
        results = pool.map(run_test, jobs, chunksize=4)
    for r in results:
        r["category"] = "" if r["result"] in ("pass", "skip") else categorize(r)
    with open(args.csv, "w", newline="") as fd:
        w = csv.DictWriter(fd, ["test", "type", "flags", "result", "category", "detail"])
        w.writeheader()
        w.writerows(results)
    counts = {}
    for r in results:
        counts[r["result"]] = counts.get(r["result"], 0) + 1
    ran = sum(v for k, v in counts.items() if k != "skip")
    print("total %d: %s" % (len(results), ", ".join("%s %d" % kv for kv in sorted(counts.items()))))
    if ran:
        print("pass rate (of %d run): %.1f%%" % (ran, 100.0 * counts.get("pass", 0) / ran))
    print("csv:", args.csv)


if __name__ == "__main__":
    main()
