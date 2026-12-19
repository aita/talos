// A blank ordered port connection leaves the port unconnected, so an input
// with a default value takes it (IEEE 1800-2017 23.2.2.4, 23.3.2.1); an
// empty named parameter override keeps the default (23.10.2.2).
module m #(parameter int P = 4, parameter int Q = 5) (input int a, input int b = 7, input logic [3:0] c, output int y);
  assign y = a * 100 + b * 10 + c + P * 1000 + Q * 10000;
endmodule
module top;
  int y1, y2, y3;
  m #(.P(), .Q(1)) u1(1, , 4'd2, y1);
  m u2(.a(3), .y(y2), .c());
  m #(2) u3(.a(5), .y(y3));
  initial #1 $display("%0d %0d %0d", y1, y2, y3);
endmodule
