// Reading a member of a tagged union that is not the current one is a
// run-time error (IEEE 1800-2017 11.9): the simulation stops.
module top;
  typedef union tagged {
    void Invalid;
    int Valid;
  } VInt;
  VInt a, b;
  int c;
  initial begin
    a = tagged Invalid;
    b = tagged Valid (42);
    c = b.Valid;
    $display("c=%0d", c);
    #3 c = a.Valid;
    $display("not reached");
  end
endmodule
