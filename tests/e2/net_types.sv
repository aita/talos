module t;
  reg a, b;
  wand wa;
  wor wo;
  triand ta;
  trior to;
  tri0 t0;
  tri1 t1;
  supply0 gnd;
  supply1 vdd;
  tri0 [3:0] t0v;
  tri1 [3:0] t1v;
  assign wa = a; assign wa = b;
  assign wo = a; assign wo = b;
  assign ta = a; assign ta = b;
  assign to = a; assign to = b;
  assign t0 = a;
  assign t1 = b;
  assign t1v[1:0] = {a, b};
  wire [1:0] g2 = {gnd, vdd};
  initial begin
    $monitor("%0t a=%b b=%b wand=%b wor=%b triand=%b trior=%b tri0=%b tri1=%b t0v=%b t1v=%b g=%b",
             $time, a, b, wa, wo, ta, to, t0, t1, t0v, t1v, g2);
    a = 0; b = 0;
    #1 a = 1;
    #1 b = 1;
    #1 a = 1'bz;
    #1 b = 1'bz;
    #1 a = 1'bx;
    #1 a = 1'bz;
    #1 a = 0; b = 1'bx;
    #1 $finish;
  end
endmodule
