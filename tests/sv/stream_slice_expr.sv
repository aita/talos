// The slice size of a streaming concatenation is a constant expression
// (IEEE 1800-2017 11.4.14): here a parameter expression and a type.
// Expected output as Verilator 5.020 (iverilog 12 does not parse these slice sizes).
module top;
  localparam int N = 2;
  logic [15:0] a = 16'h1234, b;
  initial begin
    b = {<< N*2 {a}};
    $display("%h", b);
    b = {<< (N+2)*2 {a}};
    $display("%h", b);
    b = {<< byte {a}};
    $display("%h", b);
  end
endmodule
