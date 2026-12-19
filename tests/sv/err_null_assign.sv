// rejected: null is assigned to a class handle, chandle, event or virtual
// interface only (IEEE 1800-2017 8.4, 6.14)
module top;
  logic val;
  initial val = null;
endmodule
