// rejected: a pure virtual method in a class that is not virtual (IEEE 1800-2017 8.21)
module top;
  class C;
    pure virtual function int get();
  endclass
endmodule
