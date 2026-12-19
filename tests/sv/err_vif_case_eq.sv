// rejected: a virtual interface is compared with == and != only (IEEE 1800-2017 25.9)
interface bus_if;
  logic [7:0] data;
endinterface
module top;
  bus_if b0();
  virtual bus_if v;
  initial begin
    v = b0;
    if (v === b0) $display("same");
  end
endmodule
