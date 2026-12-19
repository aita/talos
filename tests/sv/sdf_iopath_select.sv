// talos-flags: --specify
// Module paths to selected bits of a vector output have their own delays
// (IEEE 1800-2017 30.4.4); SDF IOPATH entries match a path by its port
// selects, edge and condition; CONDELSE matches the ifnone path; a
// wildcard CELL INSTANCE (*) annotates every instance of the cell type;
// entries without a matching path are reported.
`timescale 1ns/1ns
module bits(input [1:0] A, input S, output [1:0] Z);
  assign Z = A;
  specify
    (A[0] => Z[0]) = 1;
    if (S) (A[1] => Z[1]) = 2;
    ifnone (A[1] => Z[1]) = 3;
  endspecify
endmodule
module top;
  reg [1:0] a;
  reg s;
  wire [1:0] z0, z1;
  bits u0(a, s, z0);
  bits u1(a, s, z1);
  initial begin
    $sdf_annotate("tests/sv/sdf_iopath_select.sdf", top);
    $monitor("%0t z0=%b z1=%b", $time, z0, z1);
    a = 0; s = 1;
    #50 a = 2'b11;
    #50 s = 0; a = 0;
    #50 $finish(0);
  end
endmodule
