// drivers with a delay drive x until their first update (IEEE 1364-2005
// 4.6): gates with strength (bufif, notif) and drivers of nets with several
// drivers start at x, not z; a turn-off delay then applies to x -> z
module top;
  reg a = 1, b = 0;
  wire w1, w2, w3, w4, w5;
  wire [3:0] v1;
  tri [1:0] t;
  bufif0 #2 g1 (w1, a, b);
  and #2 g2 (w2, a, b);
  notif1 #(2, 3, 4) g3 (w3, a, b);
  assign #2 w4 = a;
  assign #2 v1 = a;
  buf #2 (w5, a);
  assign #3 t[0] = a;
  assign t[1] = b;
  initial $monitor("%0t %b %b %b %b %b %b %b", $time, w1, w2, w3, w4, v1, w5, t);
  initial #6 $finish;
endmodule
