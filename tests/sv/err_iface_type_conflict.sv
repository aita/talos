// rejected: an interface class inherits the parameter T from two interface
// classes and does not declare T itself (IEEE 1800-2017 8.26.6.2)
module top;
  interface class IA #(type T = logic);
    pure virtual function void put(T a);
  endclass
  interface class IB #(type T = logic);
    pure virtual function T get();
  endclass
  interface class IC #(type U = logic) extends IA #(U), IB #(U);
  endclass
endmodule
