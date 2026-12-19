// rejected: a distribution on a randc variable (18.5.4)
module top;
  class C;
    randc bit [3:0] v;
    constraint d { v dist {0 := 1, [1:15] := 2}; }
  endclass
  initial begin C c = new; void'(c.randomize()); end
endmodule
