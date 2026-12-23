//! End-to-end tests of the `talos` command line: tiny designs are run with the
//! interpreter and with the JIT and their output is checked. No external
//! tools (iverilog, Verilator, a C compiler) are needed.

use std::path::PathBuf;
use std::process::{Command, Output};

fn talos() -> Command {
    Command::new(env!("CARGO_BIN_EXE_talos"))
}

/// write `src` to a fresh file below the cargo test directory
fn write_sv(name: &str, src: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    p
}

fn run(file: &PathBuf, flags: &[&str]) -> Output {
    talos().arg("run").args(flags).arg(file).output().expect("cannot run talos")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// run in every mode and require the same expected stdout
fn check_all_modes(name: &str, src: &str, expect: &str) {
    let f = write_sv(name, src);
    for flags in [&[][..], &["--jit"], &["--jit", "--two-state"]] {
        let o = run(&f, flags);
        assert!(o.status.success(), "{} {:?}: {}", name, flags, String::from_utf8_lossy(&o.stderr));
        assert_eq!(stdout(&o), expect, "{} with {:?}", name, flags);
    }
}

#[test]
fn hello() {
    check_all_modes(
        "hello.sv",
        r#"module top;
  initial begin
    $display("hello, %0d %s %h", 42, "world", 8'hab);
    $finish;
  end
endmodule
"#,
        "hello, 42 world ab\n",
    );
}

#[test]
fn counter_with_clock() {
    check_all_modes(
        "counter.sv",
        r#"module top;
  logic clk = 0;
  logic [7:0] cnt = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) cnt <= cnt + 1;
  initial begin
    #52;
    $display("t=%0t cnt=%0d", $time, cnt);
    $finish;
  end
endmodule
"#,
        "t=52 cnt=5\n",
    );
}

#[test]
fn module_hierarchy_and_parameters() {
    check_all_modes(
        "hier.sv",
        r#"module add #(parameter W = 4) (input logic [W-1:0] a, b, output logic [W:0] s);
  assign s = a + b;
endmodule
module top;
  logic [7:0] a, b;
  logic [8:0] s;
  add #(.W(8)) u (.a(a), .b(b), .s(s));
  initial begin
    a = 200; b = 100;
    #1 $display("%0d", s);
  end
endmodule
"#,
        "300\n",
    );
}

#[test]
fn classes_and_queues() {
    check_all_modes(
        "classes.sv",
        r#"class Base;
  virtual function string name(); return "base"; endfunction
endclass
class Derived extends Base;
  function string name(); return "derived"; endfunction
endclass
module top;
  int q[$];
  initial begin
    Derived d = new;
    Base b = d;
    q.push_back(3); q.push_back(1); q.push_back(2);
    q.sort();
    $display("%s %p", b.name(), q);
  end
endmodule
"#,
        "derived '{1, 2, 3}\n",
    );
}

#[test]
fn x_propagation_in_four_state_modes() {
    let f = write_sv(
        "xprop.sv",
        r#"module top;
  logic [3:0] v;
  initial begin
    $display("%b", v);
    v = 4'b1x0z;
    $display("%b %b", v, v + 4'd1);
  end
endmodule
"#,
    );
    for flags in [&[][..], &["--jit"]] {
        let o = run(&f, flags);
        assert!(o.status.success());
        assert_eq!(stdout(&o), "xxxx\n1x0z xxxx\n", "{:?}", flags);
    }
}

#[test]
fn defines_plusargs_and_top() {
    let f = write_sv(
        "args.sv",
        r#"module other; initial $display("other"); endmodule
module top;
  integer n;
  initial begin
    if ($value$plusargs("N=%d", n)) $display("N=%0d W=%0d", n, `W);
  end
endmodule
"#,
    );
    let o = talos().args(["run", "-s", "top", "-DW=8"]).arg(&f).arg("+N=7").output().unwrap();
    assert!(o.status.success());
    assert_eq!(stdout(&o), "N=7 W=8\n");
    let o = talos().args(["run", "+define+W=3", "+N=1", "--top", "top"]).arg(&f).output().unwrap();
    assert_eq!(stdout(&o), "N=1 W=3\n");
}

#[test]
fn finish_stops_and_max_time_limits() {
    let f = write_sv(
        "maxtime.sv",
        r#"module top;
  initial forever begin #10 $display("tick %0t", $time); end
endmodule
"#,
    );
    let o = run(&f, &["--max-time", "25"]);
    assert!(o.status.success());
    assert_eq!(stdout(&o), "tick 10\ntick 20\n");
}

#[test]
fn check_subcommand_reports_errors() {
    let good = write_sv("check_ok.sv", "module top; endmodule\n");
    let o = talos().arg("check").arg(&good).output().unwrap();
    assert!(o.status.success());
    let bad = write_sv("check_bad.sv", "module top; initial begin $display( ; end endmodule\n");
    let o = talos().arg("check").arg(&bad).output().unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("check_bad.sv"));
}

#[test]
fn version() {
    let o = talos().arg("--version").output().unwrap();
    assert!(o.status.success());
    assert_eq!(stdout(&o), format!("talos {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn bad_usage_fails() {
    let o = talos().args(["run", "--no-such-option", "x.sv"]).output().unwrap();
    assert!(!o.status.success());
    let o = talos().args(["run", "/nonexistent/design.sv"]).output().unwrap();
    assert!(!o.status.success());
}

#[test]
fn coverage_database_merge_and_report() {
    let f = write_sv(
        "cov.sv",
        r#"module top;
  logic [1:0] v;
  covergroup cg; coverpoint v; endgroup
  cg c = new;
  initial begin
    v = 2'd1; c.sample();
    v = 2'd2; c.sample();
  end
endmodule
"#,
    );
    let db = f.with_file_name("cov1.db");
    let merged = f.with_file_name("cov_merged.db");
    let o = run(&f, &["--coverage-db", db.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = talos().args(["cov", "merge", "-o"]).arg(&merged).arg(&db).arg(&db).output().unwrap();
    assert!(o.status.success());
    let o = talos().args(["cov", "report"]).arg(&merged).output().unwrap();
    assert!(o.status.success());
    let t = stdout(&o);
    assert!(t.contains("covergroup cg: 50.00%"), "{}", t);
}

/// run in both engines: a run-time error whose message contains each of `msgs`
fn check_error(name: &str, src: &str, flags: &[&str], msgs: &[&str]) {
    let f = write_sv(name, src);
    for engine in ["--jit", "--no-jit"] {
        let mut a = vec![engine];
        a.extend(flags);
        let o = run(&f, &a);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.status.code(), Some(1), "{} {:?}: {}", name, a, err);
        for m in msgs {
            assert!(err.contains(m), "{} {:?}: no '{}' in: {}", name, a, m, err);
        }
    }
}

#[test]
fn endless_loops() {
    check_error("endless_true.sv", "module t; int i;\ninitial\n  while (1) i++;\nendmodule\n", &[], &["t.initial: endless loop", "endless_true.sv:3"]);
    check_error("endless_forever.sv", "module t; event e; initial forever -> e; endmodule\n", &[], &["endless loop"]);
    check_error(
        "endless_wait.sv",
        "module t; bit done; int n;\ninitial #5 done = 1;\ninitial begin #1; while (!done) n++; end\nendmodule\n",
        &[],
        &["error at time 1", "endless loop", "endless_wait.sv:3"],
    );
    check_error("endless_time.sv", "module t; int n; initial while ($time < 5) n++; endmodule\n", &[], &["endless loop"]);
    check_error(
        "endless_always.sv",
        "module t; logic c = 0, go = 1; logic [7:0] x = 0;\nalways #1 c = ~c;\nalways @(posedge c) while (go) x = x + 1;\nendmodule\n",
        &[],
        &["error at time 1", "endless loop", "endless_always.sv:3"],
    );
}

#[test]
fn loops_that_end() {
    // similar to endless ones, but left by break, disable, $finish or their
    // condition
    check_all_modes(
        "loops_end.sv",
        r#"module t;
  logic [3:0] a = 5; int n, k; bit g;
  function automatic void clear(ref bit b); while (b) g = 0; endfunction
  initial begin
    do n++; while (0);
    while (a) a = a >> 1;
    while (1) begin n++; if (n > 5) break; end
    begin : lp forever begin k++; if (k > 20) disable lp; end end
    while (a == 0) a[1] = 1;
    while (g) n++;
    g = 1; clear(g);
    $display("%0d %0d %0d %0d", n, k, a, g);
    for (;;) begin n += 2; if (n > 50) begin $display("%0d", n); $finish; end end
  end
endmodule
"#,
        "6 21 2 0\n52\n",
    );
}

#[test]
fn finish_in_a_compiled_loop() {
    check_all_modes(
        "finish_loop.sv",
        r#"module t;
  logic c = 0; logic [31:0] x = 0;
  always #1 c = ~c;
  always @(posedge c) while (1) begin x = x + 1; if (x == 100) $finish; end
  final $display("x=%0d", x);
endmodule
"#,
        "x=100\n",
    );
}

#[test]
fn zero_delay_loops() {
    let lim = &["--max-deltas", "1000"][..];
    let msg = "no time advance after 1000 delta cycles";
    check_error("delta_nba.sv", "module t; logic a = 0;\nalways @(a) a <= ~a;\ninitial #3 a = 1;\nendmodule\n", lim, &["error at time 3", msg, "t.always (", "delta_nba.sv:2"]);
    check_error("delta_comb.sv", "module t; wire a, b; logic en = 0;\nassign a = en ? ~b : 1'b0;\nassign b = a; initial #3 en = 1;\nendmodule\n", lim, &["error at time 3", msg, "t.assign"]);
    check_error("delta_zero.sv", "module t; logic a = 0;\nalways #0 a = ~a;\nendmodule\n", lim, &[msg, "delta_zero.sv:2"]);
    check_error("delta_program.sv", "program t; initial forever #0; endprogram\n", lim, &[msg, "t.initial"]);
    // the count starts again when time advances, and 0 is no limit
    let src = "module t; int n; initial begin repeat (5) begin repeat (900) #0 n++; #1; end repeat (9000) if (n > 0) n++; $display(\"%0d\", n); end endmodule\n";
    let f = write_sv("delta_ok.sv", src);
    assert_eq!(stdout(&run(&f, lim)), "13500\n");
    let f = write_sv("delta_nolimit.sv", "module t; int n; initial begin repeat (5000) #0 n++; $display(\"%0d\", n); end endmodule\n");
    assert_eq!(run(&f, lim).status.code(), Some(1));
    assert_eq!(stdout(&run(&f, &["--max-deltas", "0"])), "5000\n");
}

/// start `src`, wait for its first line of output, send `sig`; the exit
/// status, the rest of stdout, and stderr
#[cfg(unix)]
fn interrupted(name: &str, src: &str, flags: &[&str], sig: &str) -> (Option<i32>, String, String) {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    let f = write_sv(name, src);
    let dir = f.parent().unwrap();
    let mut cmd = talos();
    cmd.arg("run").args(flags).arg(&f).current_dir(dir).stdout(Stdio::piped()).stderr(Stdio::piped());
    // (background jobs of a shell inherit an ignored SIGINT, which talos
    // leaves ignored)
    unsafe {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn signal(sig: i32, handler: usize) -> usize;
        }
        cmd.pre_exec(|| {
            signal(2, 0);
            Ok(())
        });
    }
    let mut c = cmd.spawn().unwrap();
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "ready\n");
    // (the simulation enters the loop, and its code is compiled)
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(Command::new("kill").args([sig, &c.id().to_string()]).status().unwrap().success());
    let (mut rest, mut err) = (String::new(), String::new());
    out.read_to_string(&mut rest).unwrap();
    c.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    (c.wait().unwrap().code(), rest, err)
}

#[test]
#[cfg(unix)]
fn signals_stop_the_simulation() {
    for engine in ["--jit", "--no-jit"] {
        // a loop not known to be endless, in a clocked process
        let src = "module t; logic c = 0; logic [31:0] x = 1;\nalways #1 c = ~c;\ninitial begin $display(\"ready\"); $fflush; end\nalways @(posedge c)\n  while (x != 0) x = x + 2;\nfinal $display(\"final\");\nendmodule\n";
        let (code, out, err) = interrupted("sig_loop.sv", src, &[engine], "-INT");
        assert_eq!((code, out.as_str()), (Some(130), "final\n"), "{}: {}", engine, err);
        assert!(err.contains("interrupted at time 1") && err.contains("sig_loop.sv:5"), "{}: {}", engine, err);
        // a running clock: the waveform is complete
        let vcd = format!("sig_clock{}.vcd", engine);
        let src = format!("module t; logic c = 0;\nalways #1 c = ~c;\ninitial begin $dumpfile(\"{}\"); $dumpvars; $display(\"ready\"); $fflush; end\nfinal $display(\"final %0d\", $time);\nendmodule\n", vcd);
        let (code, out, err) = interrupted("sig_clock.sv", &src, &[engine], "-TERM");
        assert_eq!(code, Some(143), "{}: {}", engine, err);
        let t = out.trim().strip_prefix("final ").unwrap_or_else(|| panic!("{}: {}", engine, out)).to_string();
        assert!(err.contains(&format!("terminated at time {}", t)), "{}: {}", engine, err);
        let p = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli").join(vcd);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(&format!("\n#{}\n", t)) && text.ends_with('\n'));
        let _ = std::fs::remove_file(p);
    }
}
