// talos-flags: --specify
// SDF COND / CONDELSE entries annotate the module paths with the same
// condition (compared by expression, literals by value) or the ifnone
// paths; an empty value () keeps that transition's delay
`timescale 1ps/1ps
module ccell(input A, E, F, output Z);
  buf (Z, A);
  specify
    if (E == 1'h1) (A => Z) = (1, 1);
    if ((!E) && F) (A => Z) = (2, 2);
    ifnone (A => Z) = (4, 4);
  endspecify
endmodule

module top;
  reg A = 0, E = 1, F = 0;
  wire [1:0] Z;
  ccell u0(A, E, F, Z[0]);
  ccell u1(A, E, F, Z[1]);
  always @(Z[0]) $display("%0t Z0=%b", $time, Z[0]);
  always @(Z[1]) $display("%0t Z1=%b", $time, Z[1]);
  initial begin
    $sdf_annotate("tests/sv/sdf_cond.sdf", top);
    #100 A = 1;
    #100 A = 0;
    #100 begin E = 0; F = 1; end
    #100 A = 1;
    #100 A = 0;
    #100 F = 0;
    #100 A = 1;
    #100 A = 0;
    #100 $finish;
  end
endmodule
