// Design for the fourth C VPI test (props_vpi.c): object properties
// (type, size, vector / scalar, signed, top module, time unit and
// precision, port direction and index) and vpi_put_value in each string
// format, read back by $display.
`timescale 1ns/1ps
module sub(input [3:0] a, output reg y, inout w);
  initial y = 0;
endmodule
module top;
  reg [7:0] r8;
  reg r1;
  reg signed [11:0] rs;
  integer n;
  real f;
  wire [3:0] w4 = r8[3:0];
  wire w1;
  parameter P = 5;
  parameter [7:0] PV = 8'h3c;
  sub u(.a(w4), .y(w1), .w());
  initial begin
    r8 = 0; r1 = 0; rs = 0; n = 0; f = 0.0;
    $vpi_props;
    $vpi_put;
    #1 $display("r8=%b rs=%0d r1=%b n=%0d f=%g", r8, rs, r1, n, f);
    $vpi_put2;
    #1 $display("r8=%b rs=%0d r1=%b n=%0d", r8, rs, r1, n);
  end
endmodule
