// $assertcontrol (IEEE 1800-2017 20.12): control_type 1..11 (Table 20-5),
// assertion_type and directive_type masks (Tables 20-6, 20-7), levels and
// the list of scopes and assertions; $asserton/off/kill (types 15) and
// $assertpasson/passoff/failon/failoff/nonvacuouson/vacuousoff (types 31),
// on concurrent, simple immediate, deferred immediate assertions and expect.
module sub(input logic clk, input logic v);
  s_imm: assert property (@(posedge clk) v) else $display("%0t s_imm fail", $time);
endmodule

module mid(input logic clk, input logic v);
  m_imm: assert property (@(posedge clk) v) else $display("%0t m_imm fail", $time);
  sub u(clk, v);
endmodule

module top;
  logic clk = 0, x = 0, y = 0;
  int ctl;
  always #5 clk = ~clk;

  // concurrent: x |-> y fails when x and !y, passes vacuously when !x
  c_imp: assert property (@(posedge clk) x |-> y)
    $display("%0t c_imp pass", $time); else $display("%0t c_imp fail", $time);
  c_cov: cover property (@(posedge clk) x) $display("%0t c_cov hit", $time);
  c_asm: assume property (@(posedge clk) !y || x) else $display("%0t c_asm fail", $time);

  mid m(clk, x);

  // immediate assertions, checked on the falling edge
  always @(negedge clk) begin
    i_simple: assert (x) $display("%0t i_simple pass", $time); else $display("%0t i_simple fail", $time);
    i_cover: cover (x) $display("%0t i_cover hit", $time);
    i_obs: assert #0 (x) else $display("%0t i_obs fail", $time);
    i_fin: assert final (x) else $display("%0t i_fin fail", $time);
  end

  initial begin
    // t=0: concurrent pass actions off; levels 2 from top: top and m, not m.u
    $assertcontrol(7, 1);                  // PassOff, concurrent only
    $assertoff(2, top);
    $asserton(0, c_imp, c_cov, c_asm);     // assertions named: levels do not matter
    #12;                                   // edges 5, 10
    $display("-- 12: types and directives, levels 1 in m");
    $assertcontrol(3, 255);                // On everything
    $assertcontrol(4, 1, 4);               // Off: concurrent assumes
    $assertcontrol(4, 8);                  // Off: final deferred immediate
    $assertoff(1, m);                      // only m.m_imm (not m.u.s_imm)
    #10;                                   // edges 15, 20
    $display("-- 22: x=1 y=0, lock");
    x = 1;
    $asserton;
    $assertcontrol(1, 2, 2);               // Lock: simple immediate cover
    $assertoff;                            // i_cover stays on
    $asserton(0, i_simple, c_imp);
    #10;                                   // edges 25, 30
    $display("-- 32: unlock; fail off, nonvacuous pass on");
    $assertcontrol(2);
    $asserton;
    $assertfailoff;
    $assertnonvacuouson;
    y = 1;
    #10;                                   // edges 35, 40
    $display("-- 42: fail on; vacuous off; pass off for the cover");
    $assertfailon;
    x = 0;
    $assertvacuousoff;
    $assertcontrol(7, 255, 2);             // PassOff: covers
    #10;                                   // edges 45, 50
    $display("-- 52: non-constant control type, kill");
    $assertpasson;
    ctl = 3;
    $assertcontrol(ctl, 255, 7, 0, top);
    $assertcontrol(ctl + 2, 2 | 4 | 8, 7, 0, top.i_obs);
    @(negedge clk);                        // 60: i_simple, i_fin report
    #1 $display("-- 61: kill flushes a pending deferred report");
    k_obs: assert #0 (0) else $display("%0t k_obs fail", $time);
    k_keep: assert #0 (0) else $display("%0t k_keep fail", $time);
    $assertkill(0, k_obs);
    #1 $display("-- 62: expect off goes on; invalid control type");
    $assertcontrol(4, 16);
    expect (@(posedge clk) y) $display("%0t expect pass", $time);
    $display("%0t after expect", $time);
    $assertcontrol(12);
    $assertcontrol(3, 16);
    expect (@(posedge clk) y) $display("%0t expect pass", $time);
    $display("%0t after expect", $time);
    $finish;
  end
endmodule
