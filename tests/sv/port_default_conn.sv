// Default values of input ports (IEEE 1800-2017 23.2.2.4): used for a
// port left out of the connections (also an omitted trailing ordered
// port, or one `.*` finds no signal for); an explicitly empty `.p()`
// leaves the port unconnected
module M (
    output logic [3:0] a,
    input  logic [3:0] b,
    input  logic [3:0] c = 4'd2,
    input  logic [3:0] d = 4'd4
);
  assign a = b + c + d;
endmodule

module N(input wire [3:0] p = 4'h7, input wire [3:0] q = 4'h1, output wire [3:0] y, output wire [3:0] z);
  assign y = p;
  assign z = q;
endmodule

module top;
  logic [3:0] a1, a2, a3, a4;
  wire [3:0] p = 4'h3;
  wire [3:0] y1, y2, y3, y4, z1, z2, z3, z4;
  M m1 (a1, 4'd1, 4'd8);
  M m2 (a2, 4'd1);
  M m3 (.a(a3), .b(4'd1), .d());
  M m4 (.a(a4), .b(4'd1));
  N n1 (.p(), .y(y1), .z(z1), .*);
  N n2 (.*, .p(), .y(y2), .z(z2));
  N n3 (.y(y3), .z(z3), .*);
  N n4 (.y(y4), .z(z4));
  initial begin
    #1;
    $display("%0d %0d %b %0d", a1, a2, a3, a4);
    $display("%h %h %h %h", y1, y2, y3, y4);
    $display("%h %h %h %h", z1, z2, z3, z4);
  end
endmodule
