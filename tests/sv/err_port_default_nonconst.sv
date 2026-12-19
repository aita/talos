// rejected: the default value of a port is not a constant expression
// (23.2.2.4)
reg [7:0] v;
module m(input wire [7:0] i = v, output wire [7:0] o);
  assign o = i;
endmodule
module top;
  wire [7:0] r;
  m u(, r);
endmodule
