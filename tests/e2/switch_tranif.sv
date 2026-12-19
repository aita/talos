// tranif0/1, rtran, rtranif1 with strengths: x controls, pulls, weak drivers
module tb;
  reg ea, eb, va, vb, c0, c1;
  wire a, b, c, d, e, f, g;
  assign a = ea ? va : 1'bz;
  assign b = eb ? vb : 1'bz;
  tranif1 t1(a, c, c1);
  tranif0 t2(b, c, c0);
  rtran r1(c, d);
  assign (weak0, weak1) d = 1'b1;
  rtranif1 r2(d, e, c1);
  pulldown (e);
  tran t3(e, f);
  rtran r3(f, g);
  initial begin
    $monitor("%0t a=%b b=%b c=%b d=%b e=%b f=%b g=%b", $time, a, b, c, d, e, f, g);
    ea = 0; eb = 0; va = 0; vb = 0; c0 = 1; c1 = 0;
    #1 ea = 1; va = 0;
    #1 c1 = 1;
    #1 va = 1;
    #1 c1 = 1'bx;
    #1 c1 = 0; c0 = 0; eb = 1; vb = 0;
    #1 c0 = 1'bx;
    #1 ea = 0; eb = 0;
    #1 c1 = 1;
    #1 $finish;
  end
endmodule
