// A driver with highz1 (highz0) strength drives z for a 1 (0), so a change
// to that value takes the turn-off delay (IEEE 1364-2005 7.14: with two
// delays the turn-off delay is the smaller one).
module top;
  reg a, b;
  wire n1, n0;
  assign (highz1, strong0) #(4, 1) n1 = a;
  assign (strong1, highz0) #(1, 4) n0 = b;
  initial begin
    a = 0; b = 1;
    #10 a = 1; b = 0;
    #10 a = 0; b = 1;
    #10 $finish;
  end
  initial $monitor("%0t n1=%b n0=%b", $time, n1, n0);
endmodule
