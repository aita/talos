// rejected: a let called with more arguments than it has formals (11.12)
module top;
  let sum(x, y) = x + y;
  initial $display(sum(1, 2, 3));
endmodule
