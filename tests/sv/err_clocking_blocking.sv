// rejected: a clockvar is driven only by a synchronous drive (a nonblocking
// assignment, IEEE 1800-2017 14.16)
module top;
  logic clk, o;
  clocking cb @(posedge clk);
    output o;
  endclocking
  initial cb.o = 1;
endmodule
