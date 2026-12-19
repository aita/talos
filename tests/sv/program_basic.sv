// program blocks (IEEE 1800-2017 §24): expected output derived by hand.
// - program threads run in the Reactive region, after the NBA region of the
//   design (§24.3), so they see values updated by nonblocking assignments of
//   the same time step: at t=5 the program sees q=1 while the module sees q=0
// - a blocking write by a program wakes design processes only after the whole
//   reactive region set (Reactive, Re-Inactive, Re-NBA) is empty (§4.5), so
//   mirror is still 0 after `#0` (Re-Inactive) and becomes 20 by t=16
// - nonblocking assignments in programs commit in the Re-NBA region
// - when all initial procedures of all programs have ended, $finish is
//   implied (§24.7): here at t=23, killing the forever thread; final blocks
//   of modules and programs still run
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int q = 0, mirror = 0, cnt = 0;
  always @(posedge clk) q <= q + 1;
  always @(cnt) mirror = cnt * 10;
  initial begin @(posedge clk); $display("%0t module sees q=%0d", $time, q); end
  tb t(.clk(clk));
  final $display("final at %0t q=%0d cnt=%0d mirror=%0d", $time, q, cnt, mirror);
endmodule

program automatic tb(input logic clk);
  int n = 0;
  initial begin
    fork
      forever @(posedge clk) begin n++; $display("%0t program sees q=%0d", $time, top.q); end
    join_none
    repeat (2) @(posedge clk);
    top.cnt = 1;
    $display("%0t after blocking write mirror=%0d", $time, top.mirror);
    #0 $display("%0t after #0 mirror=%0d", $time, top.mirror);
    top.cnt <= 2;
    #1 $display("%0t cnt=%0d mirror=%0d", $time, top.cnt, top.mirror);
  end
  initial begin
    #23 $display("%0t second initial done", $time);
  end
  final $display("program final: %0d clock edges seen", n);
endprogram
