// read as 1364-2005 (--std-v): SystemVerilog keywords are identifiers
module legacy (input [7:0] d, output [7:0] q);
  wire [7:0] logic, int;
  assign logic = d + 1;
  assign int = logic * 2;
  assign q = int;
endmodule
