// talos-flags: --specify
// SDF INTERCONNECT and PORT delays (IEEE 1497 5.3.4, 5.3.3): the delay
// sits at the load port, so each receiver of a net sees its own delay; a
// select of a vector port delays only that bit; INCREMENT adds to the
// annotated value; min:typ:max triples follow the $sdf_annotate MTM
// argument.
`timescale 1ns/1ps
module drv(input A, output Z);
  assign Z = A;
endmodule
module rcv(input A, output Z);
  assign Z = A;
endmodule
module rcv2(input [1:0] A, output [1:0] Z);
  assign Z = A;
endmodule
module top;
  reg a;
  wire n, z1, z2;
  wire [1:0] z3;
  drv d(a, n);
  rcv r1(n, z1);
  rcv r2(n, z2);
  rcv2 r3({n, n}, z3);
  initial begin
    $sdf_annotate("tests/sv/sdf_interconnect_port.sdf", top, , , "MAXIMUM");
    $monitor("%0t z1=%b z2=%b z3=%b", $realtime, z1, z2, z3);
    #1 a = 0;
    #9 a = 1;
    #10 a = 0;
    #10 $finish(0);
  end
endmodule
