// rejected: `edge` (posedge or negedge) cannot apply to a named event
// (IEEE 1800-2017 9.4.2)
module top;
  event e;
  initial @(edge e);
endmodule
