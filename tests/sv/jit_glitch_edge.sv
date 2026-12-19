// Edges of changes that do not last: a clocked process assigns a variable
// more than once in one run (blocking or nonblocking, whole, partial or
// through a concatenation). Each assignment is an update of its own, so a
// value that goes 0 -> 1 -> 0 (or through x) is a posedge and a negedge for
// processes waiting on the variable, even though it ends where it started.
// Compiled clock domains report these edges as the interpreter sees them.
module top;
  logic clk = 0;
  integer q0 = 0;
  logic [7:0] q1 = 0;
  logic [3:0] q2 = 0;
  logic [3:0] q3 = 0;
  logic [3:0] b0 = 0;
  logic b1 = 1;
  logic [1:0] c = 0;
  int k = 5;
  always_ff @(posedge clk) begin
    // nonblocking: 0 -> 5 -> 0
    q0 <= k;
    {q0, q1} <= 3'h7;
    // nonblocking, partial: 0 -> 1 -> 0, or 0 -> x -> 0
    q2 <= c[0] ? 4'b0001 : 4'b000x;
    q2[1:0] <= 2'b00;
    // nonblocking: 1 -> 0 -> 1 on odd cycles
    q3 <= 4'b0000;
    q3 <= {3'b000, c[0]};
    // blocking: 0 -> c+1 -> 0
    b0 = c + 1;
    b0 = 0;
    // blocking: 1 -> 0 -> 1
    b1 = 0;
    b1 = 1;
    c <= c + 1;
  end
  int n0 = 0, n1 = 0, n2 = 0, n3 = 0, n4 = 0, n5 = 0, n6 = 0, n7 = 0;
  always @(posedge q0) n0++;
  always @(negedge q0) n1++;
  always @(posedge q2) n2++;
  always @(negedge q3) n3++;
  always @(posedge q3) n4++;
  always @(posedge b0) n5++;
  always @(negedge b1) n6++;
  always @(posedge b1) n7++;
  initial begin
    repeat (24) begin
      #1 clk = 1;
      #1 $display("%0d %h %b %b %b %b | %0d %0d %0d %0d %0d %0d %0d %0d",
                  q0, q1, q2, q3, b0, b1, n0, n1, n2, n3, n4, n5, n6, n7);
      clk = 0;
      #1;
    end
    $finish;
  end
endmodule
