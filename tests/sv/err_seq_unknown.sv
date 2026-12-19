// rejected: an instance of a sequence that is not declared (16.8)
module top;
  logic clk = 0, a = 0;
  assert property (@(posedge clk) a |-> no_such_seq(a));
endmodule
