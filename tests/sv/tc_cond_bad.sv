// A comparison in a timing check condition takes a scalar constant
// (1'b0, 1'b1, 0 or 1) on its right (IEEE 1800-2017 31.4).
module top(input C, D, E);
  reg n;
  specify
    $setup(D, posedge C &&& (E === 1'bx), 10, n);
  endspecify
endmodule
