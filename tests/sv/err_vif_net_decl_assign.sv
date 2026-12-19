// a member of a virtual interface in a net declaration assignment
// (IEEE 1800-2017 25.9)
interface bus_if;
  logic [7:0] data;
endinterface
module top;
  bus_if a();
  virtual bus_if vif = a;
  wire [7:0] w = vif.data;
endmodule
