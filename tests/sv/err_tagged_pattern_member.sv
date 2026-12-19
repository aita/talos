// a tagged pattern naming a member the union does not have
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  initial case (v) matches
    tagged Valid .n: $display(n);
    tagged Other .n: $display(n);
  endcase
endmodule
