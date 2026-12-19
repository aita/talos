// Port coercion (IEEE 1800-2017 23.3.3.7, 1364-2005 12.3.10): a net port
// connected through a part select or a concatenation port member collapses
// with the outer net, so a port driven from the "wrong" side still works.
// (.expect: iverilog 12 does not coerce concatenation port members; its
// master branch does, with these results.)
module cin(.p({a, b}));
  input a, b;
  assign b = 1'b1;
endmodule

module cout(.p({a, b}));
  output a, b;
  assign a = ~b;
endmodule

// a plain input port driven inside, connected to a bit of a bus
module din(input wire a);
  assign a = 1'b0;
endmodule

// an output port read inside, its outer bit driven by someone else
module dout(output wire y, output wire r);
  assign r = y;
endmodule

// tri-state outputs onto one bus bit: strengths survive the port
module tdrv(output wire y, input wire d, input wire en);
  bufif1 (weak0, weak1) g(y, d, en);
endmodule

// ordinary directions: no coercion needed
module pass2(input wire [1:0] i, output wire [1:0] o);
  assign o = ~i;
endmodule

module test;
  wire [1:0] p1;
  cin u1(.p(p1));

  wire [1:0] p2;
  assign p2[0] = 1'b0;
  cout u2(.p(p2));

  wire [3:0] bus;
  din u3(.a(bus[2]));

  wire [1:0] q;
  wire rr;
  assign q[1] = 1'b1;
  dout u4(.y(q[1]), .r(rr));

  wire [1:0] tb;
  reg d1, d2, e1, e2;
  tdrv t1(.y(tb[0]), .d(d1), .en(e1));
  tdrv t2(.y(tb[0]), .d(d2), .en(e2));
  assign (strong0, strong1) tb[1] = 1'b1;

  reg [1:0] iv;
  wire [3:0] ov;
  pass2 u5(.i(iv), .o(ov[2:1]));

  initial begin
    iv = 2'b01;
    d1 = 0; d2 = 1; e1 = 1; e2 = 0;
    #1;
    $display("p1=%b p2=%b bus=%b q=%b rr=%b ov=%b", p1, p2, bus, q, rr, ov);
    $display("tb=%b u1.a=%b u1.b=%b u2.a=%b u2.b=%b", tb, u1.a, u1.b, u2.a, u2.b);
    e2 = 1;
    #1 $display("both on: tb=%b %v", tb, tb[0]);
    e1 = 0;
    #1 $display("t2 only: tb=%b %v", tb, tb[0]);
    e2 = 0;
    #1 $display("off: tb=%b", tb);
  end
endmodule
