// two-state members of packed structs, selects of two-state values with
// an x/z or out-of-range index, two-state parameters and casts
module top;
  typedef struct packed {
    logic [3:0] four;
    bit [3:0] two;
  } v_t;
  typedef bit [7:0] bits_t;
  localparam bits_t P = 8'bx1;
  localparam bits_t PW = 8'd0 ** -8'sd1;
  v_t v;
  bit [3:0] b2;
  logic [3:0] b4;
  reg [3:0] index;
  real zero = 0.0;

  function [7:0] cf(input [7:0] x);
    bit [3:0] t;
    logic [3:0] f;
    {t, f} = x;
    cf = {t, f};
  endfunction
  localparam [7:0] C = cf(8'bx1z0_z01x);

  initial begin
    v = 8'hf5;
    v.two /= 0;
    $display("%b", v);
    v = 8'bxxxx_xxxx;
    $display("%b", v);
    v = 8'hf5;
    {v.four, v.two} &= 8'bxxxxxxxx;
    $display("%b", v);
    v = 8'hf5;
    v.two[1:0] <= 2'bxz;
    #1 $display("%b", v);
    b2 = 4'b1010;
    b4 = 4'b1010;
    index = 4'bx;
    $display("%b", {b2[index], b2[index +: 4], b4[index], b4[index +: 4]});
    index = 2;
    $display("%b", {b2[index], b2[index +: 4], b4[index], b4[index +: 4]});
    $display("%b %b %b %b", P, PW, bits_t'(zero / zero), C);
  end
endmodule
