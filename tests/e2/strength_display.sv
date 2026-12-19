// %v: the strength of nets and variables (St1, Pu0, HiZ, StX, WeH, 36X,
// 631 ...), strength resolution of drivers, tri0 / tri1 / supply nets,
// bufif with an unknown control (H / L), and strength reduction through
// tran (supply -> strong) and rtran (supply -> pull -> weak -> medium -> small)
module t;
  reg r, d, c, e;
  reg [3:0] rv;
  integer i;
  wire a, b, cc, g;
  assign (pull0, pull1) a = r;
  assign (weak0, weak1) b = r;
  assign (strong0, weak1) cc = r;
  assign (highz0, strong1) g = r;
  assign (pull0, highz1) g = 1'b0;
  wire dd, ee, ff;
  assign (pull0, pull1) dd = 1'b1;
  assign (weak0, weak1) dd = 1'b0;
  assign (pull0, pull1) ee = 1'b1;
  assign (pull0, pull1) ee = 1'b0;
  assign (strong0, strong1) ff = 1'b1;
  assign (weak0, weak1) ff = 1'bx;
  supply0 s0;
  supply1 s1;
  tri0 t0;
  tri1 t1;
  wire n1, n2, n3, n4;
  bufif1 (n1, d, c);
  assign (weak0, weak1) n1 = e;
  bufif1 (pull0, pull1) (n2, d, c);
  assign (weak0, weak1) n2 = e;
  bufif1 (n3, d, c);
  bufif1 (pull0, pull1) (n3, e, c);
  bufif0 (weak0, weak1) (n4, d, c);
  wire [3:0] v;
  assign (pull0, weak1) v = {d, e, r, c};
  wire pu, w1, w2, w3, w4, w5, w6;
  assign (pull0, pull1) pu = d;
  rtran (s1, w1);
  tran (s0, w2);
  rtran (pu, w3);
  rtran (w3, w4);
  rtran (w4, w5);
  rtran (w5, w6);
  initial begin
    r = 1; d = 1; c = 1'bx; e = 1; rv = 4'b10xz; i = 5;
    #1 $display("%v %v %v %v | %v %v %v", a, b, cc, g, dd, ee, ff);
    $display("%v %v %v %v | %V %v %v", s0, s1, t0, t1, r, rv, rv[3]);
    $display("%v", i);
    $display("[%5v] [%0v] [%-5v] [%v]", a, a, a, v[2:1]);
    $display("%v %v %v %v %v", n1, n2, n3, n4, v);
    $display("%v %v %v %v %v %v %v", pu, w1, w2, w3, w4, w5, w6);
    r = 0; e = 0;
    #1 $display("%v %v %v %v", a, b, cc, g);
    $display("%v %v %v %v %v", n1, n2, n3, n4, v);
    r = 1'bx; d = 0;
    #1 $display("%v %v %v %v", a, b, cc, g);
    $display("%v %v %v %v %v", n1, n2, n3, n4, v);
    $display("%v %v %v %v %v %v %v", pu, w1, w2, w3, w4, w5, w6);
    r = 1'bz; c = 1'bz; e = 1'bx;
    #1 $display("%v %v %v %v", a, b, cc, g);
    $display("%v %v %v %v %v", n1, n2, n3, n4, v);
    $display("%-6v|%6v|", n1, n2);
    c = 1; d = 1'bx;
    #1 $display("%v %v %v %v %v", n1, n2, n3, n4, v);
    $display("%v %v %v %v %v %v %v", pu, w1, w2, w3, w4, w5, w6);
  end
endmodule
