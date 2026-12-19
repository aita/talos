// $sdf_annotate: IOPATH delays replace the specify path delays
// (compiled with -gspecify; the SDF TIMESCALE equals the module time unit,
// as iverilog ignores it; the inputs stay x at time 0 because iverilog
// propagates the time 0 changes with the unannotated delays)
`timescale 1ns/1ps
module and2(input a, input b, output y);
  assign y = a & b;
  specify
    (a => y) = 1;
    (b => y) = 1;
  endspecify
endmodule
module inv(input a, output y);
  assign y = ~a;
  specify
    (a => y) = 1;
  endspecify
endmodule
module top;
  reg a, b; wire y1, y2, n1, n2;
  and2 u1(a, b, y1);
  and2 u2(a, b, y2);
  inv i1(a, n1);
  inv i2(b, n2);
  // printing starts once every output is defined (also in --two-state)
  initial #12 $monitor("%t a=%b b=%b y1=%b y2=%b n1=%b n2=%b", $time, a, b, y1, y2, n1, n2);
  initial begin
    $sdf_annotate("tests/e2/sdf_annotate.sdf", top);
    #5 a = 0; b = 0;
    #10 a = 1;
    #10 b = 1;
    #10 b = 0;
    #10 a = 0;
    #10 $finish;
  end
endmodule
