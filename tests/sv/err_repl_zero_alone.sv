// a zero replication that is not inside a concatenation with another
// operand of positive size is an error (IEEE 1800-2017 11.4.12.1)
module top;
  logic [7:0] a = 8'hA5;
  initial $display("%h", {0{a}});
endmodule
