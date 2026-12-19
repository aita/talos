// rejected: an output port without a data type is a net, which a procedure
// cannot assign (IEEE 1800-2017 23.2.2.3, 10.4)
module top(input clk, input a, output b);
  always @(posedge clk) b <= a;
endmodule
