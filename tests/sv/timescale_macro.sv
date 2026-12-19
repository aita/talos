// Text macros in the arguments of `timescale are expanded.
`define UNIT 1ns
`define PREC 100ps
`define TS `UNIT/`PREC
`timescale `UNIT/`PREC
module top;
  sub s();
  initial begin
    #1.25 $display("%t %0.2f", $realtime, $realtime);
    s.show;
  end
endmodule
`timescale `TS
module sub;
  task show;
    #2.5 $display("%0.2f", $realtime);
  endtask
endmodule
