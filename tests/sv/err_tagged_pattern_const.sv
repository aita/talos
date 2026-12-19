// a constant pattern does not match a tagged union value
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  initial case (v) matches
    5: $display("five");
  endcase
endmodule
