// `.*` connects a port only to a name declared before the instance (IEEE
// 1800-2017 23.3.2.4); an unconnected input with a default value takes it.
// An undeclared identifier in a port connection creates an implicit net
// (6.10).
// Neither iverilog 12 nor Verilator 5.020 supports default port values.
module child(input wire value = 1'b0, input wire [3:0] k, output wire result, output wire [3:0] kk);
  assign result = value;
  assign kk = k + 1;
endmodule
module top;
  wire result;
  wire [3:0] k = 4'd6, kk;
  child c1(.result(result), .*);
  wire value = 1'b1;
  child c2(.value(value), .k(k), .result(imp), .kk());
  child c3(value, k, imp2, );
  initial #1 $display("%b %0d %b %b %0d", result, kk, imp, imp2, $bits(imp));
endmodule
