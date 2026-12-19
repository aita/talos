// rejected: a streaming concatenation used as an operand (IEEE 1800-2017 11.4.14)
module top;
  logic [7:0] a, r;
  initial r = {<<{a}} + 8'd1;
endmodule
