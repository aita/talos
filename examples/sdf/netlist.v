// A gate-level netlist (as written by a synthesis tool) of
//   q <= ~(a & b)  registered on clk
`timescale 1ns/1ps
module top_gates(input clk, input a, input b, output q, output y);
  wire n1, n2;
  NAND2 u_nand (.A(a), .B(b), .Y(n1));
  INV   u_inv  (.A(n1), .Y(n2));
  INV   u_inv2 (.A(n2), .Y(y));
  DFF   u_ff   (.CK(clk), .D(y), .Q(q));
endmodule
