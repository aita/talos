// An input port connected to a variable is a net driven by the variable:
// releasing a force on the port gives it the variable's value again, and
// forcing it leaves the variable alone (IEEE 1800-2017 23.3.3, 10.6.2)
module p(input [3:0] A, output [0:3] Y);
  assign Y = A;
endmodule
module tb;
  reg [3:0] A;
  wire [0:3] DY;
  p u(A, DY);
  initial begin
    A = 0;
    #1 force u.A = 4'b1010;
    #1 $display("%b %b %b", DY, u.A, A);
    release u.A;
    #1 $display("%b %b %b", DY, u.A, A);
    A = 1;
    #1 $display("%b %b %b", DY, u.A, A);
  end
endmodule
