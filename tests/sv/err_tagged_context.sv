// the type of a tagged union expression comes from its context
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  initial $display("%p", tagged Valid 3);
endmodule
