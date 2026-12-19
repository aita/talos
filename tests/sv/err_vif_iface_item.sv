// rejected: a virtual interface cannot be an item of an interface (IEEE 1800-2017 25.9)
interface bus_if;
  logic [7:0] data;
endinterface
interface wrap_if;
  virtual bus_if v;
endinterface
module top;
  wrap_if w0();
endmodule
