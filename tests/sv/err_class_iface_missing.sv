// rejected: a non-virtual class that does not implement a method of an
// interface class it implements (8.26.6)
module top;
  interface class I;
    pure virtual function int f();
    pure virtual function int g();
  endclass
  class C implements I;
    virtual function int f(); return 1; endfunction
  endclass
  initial begin C c = new; end
endmodule
