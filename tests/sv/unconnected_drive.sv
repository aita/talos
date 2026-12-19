// `unconnected_drive pull0/pull1 (IEEE 1800-2017 22.9): unconnected input
// ports of the modules defined in the region are pulled; outputs and
// connected inputs are not affected.
// (.expect: iverilog 12 does not pull concatenation port members; its
// master branch does, with these results.)
`unconnected_drive pull1
module up(input wire a, input wire [3:0] b, input wire c, output wire o);
  assign o = a & c;
endmodule
`nounconnected_drive

`unconnected_drive pull0
module down(.p({o, a, b}), c);
  output o;
  input a, b;
  input [1:0] c;
endmodule
`resetall

module none(input wire a);
endmodule

module test;
  wire o1, o2;
  reg drv;
  up u1(.a(), .c(1'b1), .o(o1));
  up u2(.a(drv), .c(), .o(o2));
  down d1[1:0](.p());
  down d2(.p(), .c(2'b10));
  none n1();
  initial begin
    drv = 0;
    #1;
    $display("u1: a=%b b=%b c=%b o=%b", u1.a, u1.b, u1.c, o1);
    $display("u2: a=%b b=%b c=%b o=%b %v", u2.a, u2.b, u2.c, o2, u2.b[0]);
    $display("d1: %b%b%b %b%b%b c=%b", d1[0].o, d1[0].a, d1[0].b, d1[1].o, d1[1].a, d1[1].b, d1[0].c);
    $display("d2: %b%b%b c=%b n1.a=%b", d2.o, d2.a, d2.b, d2.c, n1.a);
  end
endmodule
