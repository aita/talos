// valid counterparts of the declaration-order rules: a call and a
// hierarchical name may refer to a subroutine or instance declared later
// in the scope, and names in a module resolve to its own declarations
// (IEEE 1800-2017 23.8, 23.9)
module leaf;
  int val = 5;
endmodule
module top;
  wire a = 1'b1;
  wire y;
  initial begin
    #1 $display("%0d %0d %b", twice(4), u.val, y);
  end
  function int twice(input int v);
    return 2 * v;
  endfunction
  leaf u();
  not g(y, a);
endmodule
