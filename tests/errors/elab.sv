module sub #(parameter W=2)(input [W-1:0] a, output [W-1:0] y);
  assign y = aa; assign y = zz.q;
endmodule
module m;
  logic [7:0] v;
  logic [3:0] x, y;
  wire w = undeclared1 + undeclared1;
  sub #(.Z(3)) s0(.a(x), .y(y));
  sub s1(.b(x)), s2(.a(x), .y(v));
  nomod n1();
  initial begin
    v = 3;
    x = und2;
    y = und2 + 1;
    x = und3;
    x.foo = 1;
    s9.y = 1;
  end
  always_comb x = fun(3);
  function int f2(int q); return q + nn; endfunction
  initial begin int k; k = f2(1); k = f2(2); kk = 4; end
endmodule
