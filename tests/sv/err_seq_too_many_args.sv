// rejected: more actual arguments than the sequence has formals (16.8)
module top;
  logic clk = 0, a = 0, b = 0;
  sequence s(x);
    x ##1 x;
  endsequence
  assert property (@(posedge clk) s(a, b));
endmodule
