// rejected: null is compared for equality with a class handle, chandle,
// event or virtual interface only (IEEE 1800-2017 8.4)
module top;
  logic val;
  initial val = 1 | null;
endmodule
