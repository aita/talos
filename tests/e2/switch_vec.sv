// switch primitives on vectors, bit selects, instance arrays, net types
module tb;
  reg [3:0] pv; reg pe; reg en; reg c;
  wire [3:0] p, q, r;
  tri0 [1:0] t0;
  tri1 t1;
  supply1 vdd;
  supply0 gnd;
  wire m, n, o;
  assign p = pe ? pv : 4'bz;
  tranif1 sw[3:0] (p, q, en);           // one switch per bit (iverilog: one control bit for all)
  rtranif0 rs[1:0] (q[3:2], r[1:0], c);  // part selects
  assign (weak0, weak1) r = 4'b0101;
  tranif1 (t0[0], p[0], c);
  rtran (t1, p[3]);
  nmos (m, vdd, c);
  rtranif1 (m, n, c);
  tran (n, o);
  tranif0 (o, gnd, c);
  initial begin
    $monitor("%0t p=%b q=%b r=%b t0=%b t1=%b m=%b n=%b o=%b", $time, p, q, r, t0, t1, m, n, o);
    pe = 0; pv = 0; en = 0; c = 0;
    #1 en = 1;
    #1 pe = 1; pv = 4'b1010;
    #1 en = 0;
    #1 c = 1;
    #1 pv = 4'bx01z;
    #1 c = 1'bx;
    #1 pe = 0;
    #1 en = 1'bx;
    #1 c = 0;
    #1 en = 1;
    #1 $finish;
  end
endmodule
