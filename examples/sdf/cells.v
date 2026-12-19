// A tiny standard-cell library: each cell has zero-delay logic and a
// specify block with path delays and timing checks, as in vendor
// libraries. SDF back-annotation replaces these values.
`timescale 1ns/1ps
`celldefine
module NAND2(input A, input B, output Y);
  nand (Y, A, B);
  specify
    (A => Y) = (0.10, 0.08);
    (B => Y) = (0.12, 0.09);
  endspecify
endmodule

module INV(input A, output Y);
  not (Y, A);
  specify
    (A => Y) = (0.05, 0.04);
  endspecify
endmodule

// rising-edge D flip-flop with setup/hold check and a notifier that
// makes Q unknown after a violation
module DFF(input CK, input D, output reg Q);
  reg notifier;
  always @(posedge CK) Q <= D;
  always @(notifier) Q <= 1'bx;
  specify
    (posedge CK => (Q +: D)) = (0.20, 0.25);
    $setuphold(posedge CK, D, 0.10, 0.05, notifier);
  endspecify
endmodule
`endcelldefine
