// rejected: a timing check terminal is a port or signal of the module, not
// a hierarchical name (IEEE 1800-2017 A.7.5.3)
module leaf(input D);
endmodule
module top(input C, D);
  reg n;
  leaf nested(D);
  specify
    $setup(nested.D, posedge C, 10, n);
  endspecify
endmodule
