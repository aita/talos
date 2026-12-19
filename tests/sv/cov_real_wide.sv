// talos-flags: --coverage
// Functional coverage: real coverpoints (explicit bins with real or integer
// values and ranges, IEEE 1800-2023 §19.5) and coverpoints wider than 64
// bits (up to 127 bits): explicit bins, automatic bins, wildcard bins,
// ignore bins and a cross.
//
// Hand-derived values:
//  samples of c1 (rv, wv): (-3.25, 3) (0.0, 2**99) (1.0, 2**64)
//  (2.75, 2**64) (1e6, 2**70 + 'hF0); c2: (0.25, ...) (0.5, ...) with wv
//  still 2**70 + 'hF0
//  r: neg = [$:-0.5], small = [-0.5:0.5], one = {1.0}, mid = [1:2.5],
//     big = [100.0:$]: c1 hits neg, small, one and mid (1.0), big (2.75 is
//     in no bin) -> 5/5 = 100.00; c2 hits small only -> 1/5 = 20.00
//  w (100 bits): lo = {[0:15]}, top = {2**99}, ww = wildcard (low byte F0),
//     ig = 2**64 ignored -> lo, top, ww: 3/3 = 100.00
//  a (wv[71:0], auto_bin_max 4: bins of 2**70 values): 3, 0, 2**64, 2**64
//     in auto[0], 2**70 + 'hF0 in auto[1] -> 2/4 = 50.00
//  x = cross r, w (15 products); not sampled when w has no bin (2**64 is
//     ignored) or r has none: <neg,lo> <small,top> <big,ww> -> 3/15 = 20.00
module top;
  real rv;
  bit [99:0] wv;
  covergroup cg;
    r: coverpoint rv {
      bins neg = {[$:-0.5]};
      bins small = {[-0.5:0.5]};
      bins one = {1.0};
      bins mid = {[1:2.5]};
      bins big = {[100.0:$]};
    }
    w: coverpoint wv {
      bins lo = {[0:15]};
      bins top = {100'h8_0000_0000_0000_0000_0000_0000};
      wildcard bins ww = {100'h?_????_????_????_????_????_??F0};
      ignore_bins ig = {100'h1_0000_0000_0000_0000};
    }
    a: coverpoint wv[71:0] { option.auto_bin_max = 4; }
    x: cross r, w;
  endgroup
  cg c1 = new, c2 = new;
  initial begin
    rv = -3.25; wv = 3; c1.sample();
    rv = 0.0; wv = 100'h8_0000_0000_0000_0000_0000_0000; c1.sample();
    rv = 1.0; wv = 100'h1_0000_0000_0000_0000; c1.sample();
    rv = 2.75; c1.sample();
    rv = 1e6; wv = 100'h40_0000_0000_0000_00F0; c1.sample();
    rv = 0.25; c2.sample();
    rv = 0.5; c2.sample();
    $display("r %0.2f %0.2f", c1.r.get_inst_coverage(), c2.r.get_inst_coverage());
    $display("w %0.2f a %0.2f x %0.2f", c1.w.get_inst_coverage(), c1.a.get_inst_coverage(), c1.x.get_inst_coverage());
  end
endmodule
