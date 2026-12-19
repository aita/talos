// rejected: an input clockvar cannot be written (IEEE 1800-2017 14.3)
module top;
  logic clk, a;
  clocking cb @(posedge clk);
    input a;
  endclocking
  initial cb.a <= 1;
endmodule
