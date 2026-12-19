// interconnect nets connecting ports (IEEE 1800-2017 6.6.8)
module src(output logic [3:0] o);
  initial o = 4'h9;
endmodule
module dst(input logic [3:0] i);
  initial #1 $display("i=%h", i);
endmodule
module top;
  interconnect [3:0] bus;
  src s(bus);
  dst d(bus);
endmodule
