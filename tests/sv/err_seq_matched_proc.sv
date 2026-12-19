// rejected: .matched is only allowed in a sequence expression (16.13.5)
module top;
  logic clk = 0, a = 0;
  sequence s; @(posedge clk) a; endsequence
  always @(posedge clk) if (s.matched) $display("m");
endmodule
