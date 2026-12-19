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
