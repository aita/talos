// Real-valued nets: `wire real` declarations (with a net declaration
// assignment), real ports in both directions, force/release of a real net,
// and explicit `wire logic` / `wand logic` data types.
module sub(input wire real a, output wire real y, input real b, output real z);
  assign y = a * 2.0;
  assign z = b + 0.5;
endmodule

module sub2(a, y);
  input a;
  output y;
  wire real a;
  wire real y;
  assign y = a - 1.0;
endmodule

module top;
  real ra = 1.5, rb = 2.0, src;
  wire real wy, wz, w2;
  wire real value = src;
  wire real observed = value + 1.0;
  wire [63:0] bits = $realtobits(value);
  wire logic [3:0] lg = 4'd9;
  wand logic wa;
  assign wa = 1'b1;
  assign wa = 1'b0;
  sub s(ra, wy, rb, wz);
  sub2 s2(wy, w2);
  initial begin
    src = 2.0;
    #1 $display("%f %f %f %0d %b %f", wy, wz, w2, lg, wa, observed);
    force value = 10.0;
    #1 $display("%f", observed);
    src = 3.0;
    #1 $display("%f", observed);
    release value;
    #1 $display("%f", observed);
    src = 0.0;
    #1 $display("%h", bits);
    src = $bitstoreal(64'h8000000000000000);
    #1 $display("%h", bits);
  end
endmodule
