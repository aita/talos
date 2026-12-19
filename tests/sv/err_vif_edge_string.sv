// posedge / negedge of a string member through a virtual interface
interface bus_if;
  string s;
endinterface
module top;
  bus_if b0();
  virtual bus_if v;
  initial begin
    v = b0;
    @(negedge v.s);
  end
endmodule
