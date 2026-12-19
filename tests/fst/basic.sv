// FST output: nets, regs, wide and real values, x/z, hierarchy (see run_fst.sh)
module sub(input [3:0] a, output reg [3:0] b);
  reg x;
  always @(a) begin b = a + 1; x = a[0]; end
endmodule
module top;
  reg [3:0] a = 0; wire [3:0] b; real r = 1.5; integer i = 3;
  reg [99:0] wide = 0; reg [7:0] w = 8'b0000_1x01;
  sub s(.a(a), .b(b));
  initial begin
    $dumpvars;
    repeat (20) begin
      #3 a = a + 3; r = r * 1.5; wide = {wide[98:0], ~wide[99]};
      #2 i = i * 7; w = {w[6:0], w[7]};
    end
    #1 w = 8'bz;
  end
endmodule
