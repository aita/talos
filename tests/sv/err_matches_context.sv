// `matches` only in the condition of if or ?:
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v;
  bit b;
  initial b = v matches tagged Valid .x;
endmodule
