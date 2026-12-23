// talos check --lint: lost bits and undriven signals behind other
// expressions and calls, and the cases next to them that are fine
module top(input logic en, input logic [15:0] w, input logic [3:0] s, output wire [7:0] bus);
  function automatic logic [15:0] f16(input logic [15:0] x); return x; endfunction
  function automatic logic [7:0] f8(input logic [7:0] x); return x; endfunction
  function automatic int fint(input logic x); return x; endfunction
  logic [7:0] a, b, c, d, e, g, h, k, l, m, n, o;
  logic [7:0] u1, u2, u3, r1, r2;
  assign bus = en ? w : 'bz;       // width
  assign bus = en ? a : 'bz;
  assign a = w >> 4;               // width: 12 bits are left
  assign b = w >> 8;
  assign c = w >> s;
  assign d = w[15:4] >>> 2;        // width
  assign e = w % 300;              // width
  assign g = w % 256;
  assign h = f16(w);               // width
  assign k = f8(w[7:0]);
  assign l = fint(en);
  assign m = 16'hzzzz;
  assign n = 16'h1xxx;             // width
  assign o = f8(u1);               // undriven: u1
  logic [31:0] rnd;
  initial begin
    $display("%h", u2);            // undriven: u2
    rnd = $urandom;
    r1 = u3;                       // undriven: u3
    void'($sscanf("12", "%d", r2));
    $display("%h", r2);
  end
endmodule
