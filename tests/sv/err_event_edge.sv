// rejected: posedge of a named event (IEEE 1800-2017 15.5)
module top;
  event e;
  initial @(posedge e);
endmodule
