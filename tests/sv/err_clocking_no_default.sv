// rejected: a cycle delay needs a default clocking (IEEE 1800-2017 14.11)
module top;
  logic clk;
  clocking cb @(posedge clk);
  endclocking
  initial ##1 $display("x");
endmodule
