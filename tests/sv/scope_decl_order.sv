// A simple name binds the declarations visible at the point of reference
// (IEEE 1800-2017 6.18/23.9): a reference before a local declaration of the
// same name binds the outer one; references after it bind the local one.
// The order is required for type names (6.18) and by the ivtest suite of
// iverilog master for values too (decl_before_use6,
// sv_foreach_decl_before_use); iverilog 12 and Verilator 5.020 bind the
// later local value declaration instead.
module top;
  int x = 1;
  int A [2];
  typedef logic [1:0] U;
  if (1) begin : g
    U u0;                         // the outer type U (2 bits)
    initial #1 begin
      $display("g early x=%0d u0=%0d", x, $bits(u0));
      foreach (A[i]) $display("A[%0d]", i);   // the outer A [2]
    end
    int A [4];
    int x = 2;
    typedef logic [5:0] U;
    U u1;                         // the local type U (6 bits)
    initial #2 $display("g late x=%0d u1=%0d", x, $bits(u1));
  end
  initial #3 $display("top x=%0d g.x=%0d", x, g.x);
endmodule
