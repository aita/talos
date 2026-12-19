// $monitor with %v reports changes of strength alone
module t;
  reg a, b;
  wire w;
  assign (weak0, weak1) w = a;
  assign (pull0, pull1) w = b;
  initial begin
    a = 1; b = 1'bz;
    #1 $monitor("%0t %v %b", $time, w, w);
    #1 b = 1;
    #1 b = 1'bz;
    #1 a = 0;
    #1 b = 0;
    #1 $finish;
  end
endmodule
