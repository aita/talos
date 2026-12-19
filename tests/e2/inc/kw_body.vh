  reg [3:0] int, string;
  initial begin int = 6; string = 7; #2 $display("body %0d %0d", int, string); end
