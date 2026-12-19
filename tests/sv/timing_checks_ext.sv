// talos-flags: --specify
// $nochange, $timeskew, $fullskew, and $setuphold with negative limits and
// delayed signals (IEEE 1800-2017 §31.3.6, §31.4.2, §31.4.3, §31.9);
// expected output derived by hand (iverilog ignores timing checks):
// clk rises at 10, 30, 50 and falls at 20, 40, 60.
// - $nochange(posedge clk, a, 0, 0): window (10,20): a at 15 -> violation;
//   a at 10 and 20 (window edges) and 5, 25 are outside
// - $nochange(posedge clk, b, 3, 2): window (27,42): b at 28 -> violation
//   seen at 30; b at 41 -> violation; 27 and 42 are outside
// - $nochange(posedge clk, c, -2, -3): windows (12,17), (32,37), (52,57):
//   c at 13 -> reported at the trailing edge 20, c at 56 -> at 60;
//   c at 11, 38, 51 are outside
// - $timeskew(posedge clk, posedge d, 3): d rises at 12, 35, 38
//   timer-based: no d rise by 33 and by 53 -> violations at 33, 53
//   event-based: d at 35 (5 > 3) -> violation, then dormant
//   event-based, remain active: 35 and 38 -> violations
// - $fullskew(posedge clk, posedge g, 3, 2): g rises at 8, 26, 55
//   event-based: g 26 -> clk 30 (4 > 2), clk 50 -> g 55 (5 > 3)
//   timer-based: g 8 -> clk 10 in time; g 26: expires at 28; clk 30:
//   expires at 33; clk 50: expires at 53; g 55: expires at 57
// - $setuphold(posedge clk, h, -2, 5, ..., dclk, dh): window (clk+2, clk+5):
//   h at 33 -> hold violation; h at 11, 52, 56 are outside; dclk is clk
//   delayed by 3 (one tick past the start of the window, so that the
//   value latched is the one in the window), dh is h
// - $setuphold(posedge clk, k, 4, -1, ..., dk): window (clk-4, clk-1):
//   k at 7 -> setup violation at 10, k at 47 -> at 50; k at 29, 45 are
//   outside; dk is k delayed by 2 (one tick past the end of the window)
// Notifiers start at 0 and toggle per violation.
`timescale 1ns/1ns
module chk(input clk, input a, input b, input c, input d, input g, input h, input k);
  reg n_a = 0, n_b = 0, n_c = 0, n_ts = 0, n_tse = 0, n_tsr = 0, n_fse = 0, n_fst = 0;
  reg n_h = 0, n_k = 0;
  wire dclk, dh, dk;
  specify
    $nochange(posedge clk, a, 0, 0, n_a);
    $nochange(posedge clk, b, 3, 2, n_b);
    $nochange(posedge clk, c, -2, -3, n_c);
    $timeskew(posedge clk, posedge d, 3, n_ts);
    $timeskew(posedge clk, posedge d, 3, n_tse, 1, 0);
    $timeskew(posedge clk, posedge d, 3, n_tsr, 1, 1);
    $fullskew(posedge clk, posedge g, 3, 2, n_fse, 1);
    $fullskew(posedge clk, posedge g, 3, 2, n_fst);
    $setuphold(posedge clk, h, -2, 5, n_h, , , dclk, dh);
    $setuphold(posedge clk, k, 4, -1, n_k, , , , dk);
  endspecify
  always @(n_a, n_b, n_c, n_ts, n_tse, n_tsr, n_fse, n_fst, n_h, n_k)
    $display("%0t notifiers nc=%b%b%b ts=%b%b%b fs=%b%b sh=%b%b", $time, n_a, n_b, n_c, n_ts, n_tse, n_tsr, n_fse, n_fst, n_h, n_k);
  always @(dclk, dh, dk)
    if ($time > 4) $display("%0t dclk=%b dh=%b dk=%b", $time, dclk, dh, dk);
endmodule
module top;
  reg clk = 0, a = 0, b = 0, c = 0, d = 0, g = 0, h = 0, k = 0;
  chk u(clk, a, b, c, d, g, h, k);
  always #10 clk = ~clk;
  initial begin #5 a = 1; #5 a = 0; #5 a = 1; #5 a = 0; #5 a = 1; end
  initial begin #27 b = 1; #1 b = 0; #13 b = 1; #1 b = 0; end
  initial begin #11 c = 1; #2 c = 0; #25 c = 1; #13 c = 0; #5 c = 1; end
  initial begin #12 d = 1; #2 d = 0; #21 d = 1; #2 d = 0; #1 d = 1; #7 d = 0; end
  initial begin #8 g = 1; #1 g = 0; #17 g = 1; #1 g = 0; #28 g = 1; end
  initial begin #11 h = 1; #22 h = 0; #19 h = 1; #4 h = 0; end
  initial begin #7 k = 1; #22 k = 0; #16 k = 1; #2 k = 0; end
  initial #65 $finish;
endmodule
