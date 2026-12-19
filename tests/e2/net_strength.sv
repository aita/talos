module t;
  reg a, b, c;
  wire w1, w2, w3, w4;
  assign (weak0, weak1) w1 = a;
  assign w1 = b;
  assign (pull0, pull1) w2 = a;
  assign (weak0, weak1) w2 = b;
  assign (strong0, highz1) w3 = a;
  assign (highz0, strong1) w3 = b;
  pulldown (w4);
  assign (weak0, weak1) w4 = c;
  wire (pull0, pull1) w5 = a;
  assign w5 = b;
  initial begin
    $monitor("%0t a=%b b=%b c=%b w1=%b w2=%b w3=%b w4=%b w5=%b", $time, a, b, c, w1, w2, w3, w4, w5);
    a = 0; b = 1'bz; c = 1'bz;
    #1 b = 1;
    #1 a = 1; b = 0;
    #1 b = 1'bx;
    #1 c = 1;
    #1 a = 1'bx; b = 1'bz;
    #1 a = 1; b = 1;
    #1 a = 0; b = 0;
    #1 $finish;
  end
endmodule
