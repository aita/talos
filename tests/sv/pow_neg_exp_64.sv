// Negative powers of a 64-bit base of all ones: 2**64 - 1 when the base is
// unsigned (its negative powers are 0), -1 when it is signed (IEEE
// 1800-2017 table 11-4). Compiled code took any 64-bit all-ones base for -1.
// (.expect: iverilog gives 0 for negative powers of -1 wider than 32 bits)
module top;
  logic clk = 0;
  logic [63:0] u = '1;
  logic signed [63:0] s = -1;
  logic [63:0] q0, q1, q2, q3;
  logic signed q4;
  always_ff @(posedge clk) begin
    q0 <= u ** -2;
    q1 <= u ** -1;
    q2 <= s ** -1;
    q3 <= s ** -2;
    q4 <= u ** -3;
  end
  initial begin
    repeat (20) begin
      #1 clk = 1;
      #1 $display("%h %h %h %h %b", q0, q1, q2, q3, q4);
      clk = 0;
      #1;
    end
    u = u - 1;
    s = 1;
    #1 clk = 1;
    #1 $display("%h %h %h %h %b", q0, q1, q2, q3, q4);
    $finish;
  end
endmodule
