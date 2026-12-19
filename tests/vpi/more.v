// Design for the second C VPI test (more_vpi.c): strengths, ports, named
// events, tasks / functions, force / release callbacks.
module leaf (input a, input [3:0] b, output y, inout w);
  assign y = a & b[0];
endmodule

module top;
  reg a = 0;
  reg [3:0] b = 4'b0101;
  wire y, w;
  // strengths: a pull-up, a weak and a strong driver, a resolved x
  wire p;
  assign (pull1, strong0) p = a;
  wire (weak1, weak0) wk = 1'b1;
  wire [1:0] v2;
  assign (strong1, strong0) v2[0] = 1'b1;
  assign (pull1, pull0) v2[0] = 1'b0;
  assign v2[1] = 1'bz;
  tri1 t1;
  event ev, ev2;
  reg [7:0] r = 8'h12;
  leaf u (.a(a), .b(b), .y(y), .w(w));
  task automatic do_thing(input integer n);
    #1 $display("do_thing %0d", n);
  endtask
  function [7:0] twice(input [7:0] x);
    twice = 2 * x;
  endfunction
  function real half(input real x);
    half = x / 2.0;
  endfunction
  initial begin
    $display("twice %0d half %g", twice(3), half(3.0));
    do_thing(1);
    #5 $vpi_probe;
    #1 a = 1;
    #1 $vpi_probe;
    -> ev;
    #1 -> ev2;
    #1 $vpi_trigger;
    #1 force r = 8'h55;
    #1 release r;
    #1 $vpi_force;
    #1 $display("r=%h", r);
    #1 $display("r=%h", r);
    #1 $finish;
  end
  always @(ev) $display("%0t ev triggered (SV)", $time);
endmodule
