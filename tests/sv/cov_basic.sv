// Functional coverage: explicit bins, bin arrays, ignore_bins, automatic
// bins, sample(), start()/stop(), coverpoint and covergroup coverage,
// a package covergroup with a ref argument, $get_coverage.
// Expected values (IEEE 1800-2017 §19.11, at_least = 1):
//   cp_a bins: zero, low[1], low[2], low[3], mid, high[0] = {8..11},
//   high[1] = {12,14,15} (13 is ignored)  -> 7 bins
//   cp_b: 4 automatic bins auto[0..3]
//   covergroup coverage = (cp_a% + cp_b%) / 2
package pk;
  covergroup pcg(ref int v);
    coverpoint v { bins one = {1}; bins two = {2}; bins many = {[3:$]}; }
  endgroup
endpackage

module top;
  import pk::*;
  bit [3:0] a;
  bit [1:0] b;
  int q;

  covergroup cg;
    cp_a: coverpoint a {
      bins zero = {0};
      bins low[] = {[1:3]};
      bins mid = {[4:7]};
      bins high[2] = {[8:15]};
      ignore_bins ign = {13};
    }
    cp_b: coverpoint b;
  endgroup

  cg c = new;
  pcg pc;

  initial begin
    $display("start %0.2f", c.get_coverage());                     // 0.00
    a = 0; b = 0; c.sample();
    a = 2; b = 1; c.sample();
    // cp_a 2/7, cp_b 2/4, (28.57+50)/2
    $display("%0.2f %0.2f %0.2f", c.cp_a.get_coverage(), c.cp_b.get_coverage(), c.get_inst_coverage());
    a = 13; b = 3; c.sample();   // a ignored, b = 3
    $display("%0.2f %0.2f", c.cp_a.get_coverage(), c.cp_b.get_coverage());  // 28.57 75.00
    a = 9; c.sample();           // high[0]
    a = 15; c.sample();          // high[1]
    a = 5; b = 2; c.sample();    // mid, b = 2
    // cp_a 5/7 = 71.43, cp_b 100, total 85.71
    $display("%0.2f %0.2f %0.2f", c.cp_a.get_coverage(), c.cp_b.get_coverage(), c.get_coverage());
    c.stop();
    a = 1; c.sample();           // not counted
    $display("stopped %0.2f", c.get_coverage());                   // 85.71
    c.start();
    c.sample();                  // low[1]: cp_a 6/7 = 85.71, total 92.86
    $display("started %0.2f", cg::get_coverage());
    // package covergroup sampling a variable through a ref argument
    pc = new(q);
    q = 1; pc.sample();
    q = 7; pc.sample();
    $display("pcg %0.2f", pc.get_inst_coverage());                 // 2/3 = 66.67
    // $get_coverage: average of the two covergroup types (92.86 + 66.67) / 2
    $display("all %0.2f", $get_coverage());
  end
endmodule
