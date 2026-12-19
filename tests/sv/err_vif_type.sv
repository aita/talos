// rejected: a virtual interface assigned an instance of another interface (IEEE 1800-2017 25.9)
interface bus_if;
  logic [7:0] data;
endinterface
interface other_if;
  logic [7:0] data;
endinterface
module top;
  bus_if a();
  other_if b();
  virtual bus_if vif;
  initial vif = b;
endmodule
