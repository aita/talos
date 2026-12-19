// talos-flags: --specify
// Timing checks with notifiers (IEEE 1800-2017 §31); expected output
// derived by hand from the stimulus (iverilog ignores timing checks):
//   clk rises at 10, 20, 26, 40 and falls at 15, 22, 31, 45
//   d: 1 at 9, 0 at 21, 1 at 35; rst: 1 at 1, 0 at 37, 1 at 41, 0 at 41.5
// - $setup(d, posedge clk, 3): d at 9, clk at 10: 1 < 3 -> violation at 10
// - $hold(posedge clk, d, 2): clk at 20, d at 21: 1 < 2 -> violation at 21
// - $setuphold: the same two violations, labelled setup / hold
// - $hold with `&&& en` (en = 0): the reference event is ignored
// - $width(posedge clk, 4): the pulse 20..22 is 2 < 4 -> violation at 22
// - $period(posedge clk, 10): 20..26 is 6 < 10 -> violation at 26
// - $recovery(negedge rst, posedge clk, 5): rst falls 37, clk 40 -> 3 < 5
// - $removal(negedge rst, posedge clk, 2): clk 40, rst falls 41.5 -> 1.5 < 2
//   (the rst rise at 41 is not a negedge)
// - $skew(posedge clk, posedge d, 6): clk 26, d rises 35: 9 > 6
// Notifiers start at x and toggle x -> 0 -> 1 -> 0 per violation.
`timescale 1ns/100ps
module chk(input clk, input d, input rst, input en);
  reg n_s, n_h, n_sh, n_c, n_w, n_p, n_rr, n_k;
  specify
    $setup(d, posedge clk, 3, n_s);
    $hold(posedge clk, d, 2, n_h);
    $setuphold(posedge clk, d, 3, 2, n_sh);
    $hold(posedge clk &&& en, d, 2, n_c);
    $width(posedge clk, 4, 0, n_w);
    $period(posedge clk, 10, n_p);
    $recovery(negedge rst, posedge clk, 5, n_rr);
    $removal(negedge rst, posedge clk, 2, n_rr);
    $skew(posedge clk, posedge d, 6, n_k);
  endspecify
  always @(n_s, n_h, n_sh, n_c, n_w, n_p, n_rr, n_k)
    $display("%0.1f notifiers s=%b h=%b sh=%b c=%b w=%b p=%b rr=%b k=%b", $realtime, n_s, n_h, n_sh, n_c, n_w, n_p, n_rr, n_k);
endmodule
module top;
  reg clk = 0, d = 0, rst = 0, en = 0;
  chk u(clk, d, rst, en);
  initial begin
    #1 rst = 1;
    #8 d = 1;
    #1 clk = 1;
    #5 clk = 0;
    #5 clk = 1;
    #1 d = 0;
    #1 clk = 0;
    #4 clk = 1;
    #5 clk = 0;
    #4 d = 1;
    #2 rst = 0;
    #3 clk = 1;
    #1 rst = 1;
    #0.5 rst = 0;
    #3.5 clk = 0;
    #5 $finish;
  end
endmodule
