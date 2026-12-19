// rejected: ##n in an assignment to a variable that is not a clockvar
// (IEEE 1800-2017 14.16)
module top;
  logic clk, v;
  default clocking cb @(posedge clk);
  endclocking
  initial v <= ##1 1;
endmodule
