// rejected: the same parameterized interface class inherited along two
// paths with different specializations (IEEE 1800-2017 8.26.6.3)
module top;
  interface class IBase #(type T = logic);
    pure virtual function void put(T v);
  endclass
  interface class IA extends IBase #(bit);
  endclass
  interface class IB extends IBase #(string);
  endclass
  interface class IC extends IA, IB;
  endclass
endmodule
