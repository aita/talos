// bit and part select helpers of svdpi.h
module top;
  import "DPI-C" function void b_bits(input bit [79:0] a, output bit [79:0] o);
  import "DPI-C" function void b_logic(input logic [39:0] a, output logic [39:0] o);
  bit [79:0] o;
  logic [39:0] lo;
  initial begin
    b_bits(80'h8001_2345_6789_abcd_ef10, o);
    $display("bits: %h", o);
`ifndef VERILATOR
    b_logic(40'b10xz_0110_1zz1_0000_1111_0000_1111_0000_1111_x0x0, lo);
    $display("logic: %b", lo);
`endif
    $finish;
  end
endmodule
