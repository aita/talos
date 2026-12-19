// rejected: a class implementing two interface classes whose methods have
// the same name but different prototypes cannot satisfy both
// (IEEE 1800-2017 8.26.6.1)
module top;
  interface class IA;
    pure virtual function void get();
  endclass
  interface class IB;
    pure virtual function int get();
  endclass
  class C implements IA, IB;
    virtual function void get();
    endfunction
  endclass
endmodule
