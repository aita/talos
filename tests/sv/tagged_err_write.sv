// Writing a member of a tagged union that is not the current one is a
// run-time error (IEEE 1800-2017 11.9); the assignment is not done.
module top;
  typedef union tagged packed {
    bit [7:0] A;
    struct packed { bit [3:0] x, y; } B;
  } U;
  U u;
  always @(u) $display("%0t %p", $time, u);
  initial begin
    u = tagged B '{1, 2};
    #1 u.B.y = 4'd9;
    #1 u.A <= 8'd5;
    #1 $display("not reached");
  end
endmodule
