// Functional coverage: sampling events that use constructor arguments.
// A `ref` argument used as the clock is replaced by the actual of each
// new() call; an `iff` using arguments is checked per instance.
//
// Hand-derived values (coverpoint v: 4 automatic bins, 25% per value):
//   a = new(c1, 3): posedge c1 with v = 2            -> {2}     25.00
//   b = new(c2, 1): posedge c2 with v = 2 (2 > 1, no
//                   sample), then v = 0               -> {0}     25.00
//   gs[i] = new(i) on posedge clk iff sel == i:
//     sel = 0, v = 1 / sel = 1, v = 3 / sel = 0, v = 2
//     gs[0] -> {1, 2} 50.00, gs[1] -> {3} 25.00
module top;
  bit c1, c2, clk;
  bit [1:0] v;
  int sel;
  covergroup cg(ref bit ck, input bit [1:0] lim) @(posedge ck iff (v <= lim));
    coverpoint v;
  endgroup
  covergroup cs(input int id) @(posedge clk iff (sel == id));
    coverpoint v;
  endgroup
  cg a = new(c1, 3);
  cg b = new(c2, 1);
  cs gs[2];
  initial begin
    for (int i = 0; i < 2; i++) gs[i] = new(i);
    v = 2; #1 c1 = 1; #1 c1 = 0; #1 c2 = 1; #1 c2 = 0;
    v = 0; #1 c2 = 1; #1 c2 = 0;
    sel = 0; v = 1; #1 clk = 1; #1 clk = 0;
    sel = 1; v = 3; #1 clk = 1; #1 clk = 0;
    sel = 0; v = 2; #1 clk = 1; #1 clk = 0;
    $display("%0.2f %0.2f", a.get_inst_coverage(), b.get_inst_coverage());
    $display("%0.2f %0.2f", gs[0].get_inst_coverage(), gs[1].get_inst_coverage());
  end
endmodule
