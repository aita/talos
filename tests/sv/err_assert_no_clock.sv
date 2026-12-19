// rejected: a concurrent assertion with no clock: no clocking event, no
// default clocking and not in a clocked always block (16.16)
module top;
  logic a = 0, b = 0;
  assert property (a |=> b);
endmodule
