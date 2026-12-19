// $printtimescale of a scope inside another top-level module
// (IEEE 1800-2017 20.4.2)
`timescale 1 ms / 1 us
module top();
  initial begin
    $printtimescale(mod0.m);
    $printtimescale(mod0);
    $printtimescale;
  end
endmodule

`timescale 1 us / 1 ns
module mod0();
  mod1 m();
endmodule

`timescale 1 ns / 1 ps
module mod1();
endmodule
