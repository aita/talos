// talos-flags: --relaxed-declaration-order
// With --relaxed-declaration-order (iverilog -gno-strict-net-var-declaration)
// `.*` also connects a net declared after the instance, here the implicit
// net created by a named connection that follows `.*` (a strict order
// leaves `value` unconnected, at its default 0).
module child(input wire source = 1'b0, input wire value = 1'b0, output wire result);
  assign result = value;
endmodule
module top;
  wire result;
  child c(.result(result), .*, .source(value));
  assign value = 1'b1;
  initial #1 $display("result=%b", result);
endmodule
