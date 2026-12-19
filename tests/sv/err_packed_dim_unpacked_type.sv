// rejected: packed dimensions apply to packed types only (IEEE 1800-2017 7.4.1)
typedef logic byte_array_t [1:0];
module top;
  localparam integer W = $bits(byte_array_t [3:0]);
endmodule
