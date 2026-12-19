// Unpacked array ports (IEEE 1800-2017 23.3.3.5, 7.6): a whole array of
// matching shape is connected to the port, in both directions; the
// elements correspond left to right, whatever the index ranges.
// Expected output: element mapping as Verilator 5.020 (iverilog 12 maps by index).
module m(input logic [7:0] a [0:2], output logic [7:0] b [0:2]);
  always_comb for (int i = 0; i < 3; i++) b[i] = a[i] + 8'd1;
endmodule
module top;
  logic [7:0] x [0:2];
  wire [7:0] y [0:2];
  wire [7:0] z [2:0];
  wire [7:0] r [1:3];
  m u1(.a(x), .b(y));
  m u2(.a(y), .b(z));
  m u3(.a(z), .b(r));
  initial begin
    x[0] = 1; x[1] = 2; x[2] = 3;
    #1 $display("%0d %0d %0d / %0d %0d %0d / %0d %0d %0d", y[0], y[1], y[2], z[0], z[1], z[2], r[1], r[2], r[3]);
    x[1] = 9;
    #1 $display("%0d %0d %0d / %0d %0d %0d / %0d %0d %0d", y[0], y[1], y[2], z[0], z[1], z[2], r[1], r[2], r[3]);
  end
endmodule
