// Nested module declarations (IEEE 1800-2017 23.4): a nested module is
// visible only in its parent, sees the parent's names, and is implicitly
// instantiated once (with its own name) when the parent does not
// instantiate it.
// Neither iverilog 12 nor Verilator 5.020 supports nested modules.
module top;
  int base = 40;
  module leaf(input int i, output int o);
    assign o = i + base;
  endmodule
  module solo;
    initial #1 $display("solo base=%0d", base);
  endmodule
  int r;
  leaf u(.i(2), .o(r));
  initial #2 $display("r=%0d", r);
endmodule
