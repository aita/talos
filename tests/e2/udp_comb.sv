primitive mux2(y, s, a, b);
  output y;
  input s, a, b;
  table
    // s a b : y
       0 0 ? : 0;
       0 1 ? : 1;
       1 ? 0 : 0;
       1 ? 1 : 1;
       x 0 0 : 0;
       x 1 1 : 1;
  endtable
endprimitive
primitive maj(y, a, b, c);
  output y;
  input a, b, c;
  table
    11? : 1;
    1?1 : 1;
    ?11 : 1;
    00? : 0;
    0?0 : 0;
    ?00 : 0;
  endtable
endprimitive
module t;
  reg s, a, b, c;
  wire y, m;
  mux2 u1(y, s, a, b);
  maj u2(m, a, b, c);
  integer i;
  initial begin
    for (i = 0; i < 27; i = i + 1) begin
      s = (i % 3 == 2) ? 1'bx : i % 3;
      a = ((i / 3) % 3 == 2) ? 1'bx : (i / 3) % 3;
      b = ((i / 9) % 3 == 2) ? 1'bz : (i / 9) % 3;
      c = i[0];
      #1 $display("s=%b a=%b b=%b c=%b y=%b maj=%b", s, a, b, c, y, m);
    end
  end
endmodule
