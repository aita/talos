// a module defined in a source file takes precedence over a library cell
module inv(input a, output y);
  assign y = a;  // not an inverter: the library version must not be used
endmodule
module tb;
  reg a = 0; wire y;
  inv u(a, y);
  initial begin #1 $display("a=%b y=%b", a, y); a = 1; #1 $display("a=%b y=%b", a, y); end
endmodule
