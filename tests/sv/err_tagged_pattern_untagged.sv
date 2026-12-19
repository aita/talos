// a tagged pattern does not match a value that is not a tagged union
module top;
  typedef struct { int a; int b; } S;
  S s;
  initial case (s) matches
    tagged a .n: $display(n);
  endcase
endmodule
