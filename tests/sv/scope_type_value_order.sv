// Name lookup between types and values (IEEE 1800-2017 3.13, 6.18, 23.9,
// 26.3): a name is bound by the declarations made before the reference;
// an inner declaration of a value hides an outer type of the same name and
// vice versa, and a local declaration overrides a wildcard import.
// iverilog 12 and Verilator 5.020 do not parse a type name redeclared as a value.
package p;
  typedef logic [3:0] W;
  int k = 7;
endpackage
typedef logic [7:0] T;
module top;
  import p::*;
  int k = 3;          // local k: the wildcard-imported p::k is not used
  T a;                // the $unit type T
  W w;                // the package type W
  initial begin
    begin : b1
      int T;          // a variable T hides the type T inside b1
      T = 5;
      $display("b1 T=%0d", T);
    end
    begin : b2
      typedef logic [15:0] k;   // a type k hides the variable k inside b2
      k v;
      v = '1;
      $display("b2 bits=%0d", $bits(v));
    end
    $display("T bits=%0d W bits=%0d k=%0d p::k=%0d", $bits(a), $bits(w), k, p::k);
  end
endmodule
