// rejected: weak eventually with an unbounded range (16.12.13: only
// s_eventually takes $)
module top;
  logic clk = 0, a = 0;
  assert property (@(posedge clk) eventually [1:$] a);
endmodule
