// rejected: `.*` finds no net or variable declared before the instance for
// a port without a default value (23.3.2.4)
module m(input [3:0] a, output [3:0] y);
  assign y = a;
endmodule
module top;
  wire [3:0] y;
  m u(.*);
  wire [3:0] a = 4'd3;
endmodule
