// rejected: a class extending an interface class instead of implementing
// it (8.26.2)
module top;
  interface class I; pure virtual function int f(); endclass
  class C extends I;
    virtual function int f(); return 1; endfunction
  endclass
  initial begin C c = new; end
endmodule
