// An interface port declared before its interface (IEEE 1800-2017 25.3:
// the interface name is resolved at elaboration) and an array of interface
// ports connected to an interface instance array (25.5).
// Expected output as Verilator 5.020 (iverilog 12 does not parse the port array).
module user(bus b[2], bus c);
  initial #1 $display("%0d %0d %0d", b[0].v, b[1].v, c.v);
endmodule
interface bus;
  int v;
endinterface
module top;
  bus a[2] ();
  bus s ();
  user u(a, s);
  initial begin
    a[0].v = 10;
    a[1].v = 11;
    s.v = 12;
  end
endmodule
