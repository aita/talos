// a delayed continuous assignment or gate re-evaluated to the value that
// is already pending keeps the pending update and its time; another value
// replaces it (inertial delay)
module top;
  reg a, b;
  wire n, m;
  assign #2 n = a & b;
  assign #2 m = a | b;
  and #2 g (o, a, b);
  initial begin
    a = 1;
    b = 1;
    #10 a = 1'bx;
    #1 b = 1'bx;
    #10 a = 0;
    b = 0;
    #1 a = 1'bx;
    #10 a = 1;
    b = 1;
    #1 a = 0;
    #10 $finish;
  end
  initial $monitor("%0t %b %b %b", $time, n, m, o);
endmodule
