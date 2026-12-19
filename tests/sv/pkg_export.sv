// Package export declarations (IEEE 1800-2017 26.6): a name imported into
// a package and exported is visible to importers of that package.
// Expected output as Verilator 5.020 (iverilog 12 does not parse export).
package a;
  int x = 1;
  int y = 2;
  typedef logic [5:0] t6;
endpackage
package b;
  import a::x;
  import a::t6;
  export a::x;
  export a::t6;
endpackage
package c;
  import a::*;
  export *::*;
  int z = 3;
  function int gety; return y; endfunction
endpackage
module top;
  import b::*;
  t6 v;
  initial begin
    $display("%0d %0d %0d %0d %0d", x, b::x, $bits(v), c::z, c::gety());
    $display("%0d", c::y);
  end
endmodule
