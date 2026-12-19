// `begin_keywords "1364-2005": SystemVerilog keywords are identifiers
`begin_keywords "1364-2005"
module t;
  reg [3:0] logic, bit, int;
  initial begin logic = 1; bit = 2; int = 3; $display("%0d %0d %0d", logic, bit, int); end
endmodule
`end_keywords
