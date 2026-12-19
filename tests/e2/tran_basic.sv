module tb;
  reg ea, eb, va, vb;
  wire a, b, c;
  wire [3:0] p, q;
  reg [3:0] pv; reg pe;
  assign a = ea ? va : 1'bz;
  assign b = eb ? vb : 1'bz;
  tran t1(a, b);
  tran t2(b, c);
  pullup (c);
  assign p = pe ? pv : 4'bz;
  tran t3[3:0] (p, q);
  assign (weak0, weak1) q = 4'b1010;
  initial begin
    $monitor("%0t a=%b b=%b c=%b p=%b q=%b", $time, a, b, c, p, q);
    ea = 0; eb = 0; va = 0; vb = 0; pe = 0; pv = 0;
    #1 ea = 1; va = 0;
    #1 va = 1;
    #1 ea = 0; eb = 1; vb = 0;
    #1 ea = 1; va = 1;
    #1 ea = 0; eb = 0;
    #1 pe = 1; pv = 4'b0011;
    #1 pv = 4'bxz01;
    #1 pe = 0;
    #1 $finish;
  end
endmodule
