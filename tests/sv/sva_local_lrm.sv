// The legal examples of IEEE 1800-2017 16.10 (sequences s6 and s8): x
// flows out of the `or` because both operands assign it; y flows out of the
// `and` because only one operand assigns it (x is blocked there). A display
// at the end shows each thread's value.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): element k
  logic [0:7] GO = 8'b0100_0000;
  logic [0:7] A  = 8'b0100_0000;
  logic [0:7] B  = 8'b0010_0000;
  logic [0:7] C  = 8'b0001_0000;
  logic [0:7] D  = 8'b0100_0000;
  int E[8]  = '{0, 0, 20, 0, 0, 0, 0, 0};
  int D2[8] = '{0, 0, 0, 20, 20, 0, 0, 0};
  int D3[8] = '{0, 0, 0, 0, 21, 0, 0, 0};
  wire go = GO[i], a = A[i], b = B[i], c = C[i], d = D[i];
  int e, data, data1, data2, data3;
  assign e = E[i];
  assign data = i * 10;
  assign data1 = i * 10 + 1;
  assign data2 = D2[i];
  assign data3 = D3[i];
  bit never = 0;

  property p6;
    int x, y;
    @(posedge clk) go |-> ((a ##1 (b, x = data, y = data1) ##1 c) or (d ##1 (1, x = data) ##0 (e == x))) ##1 (x == data2, $display("%0t s6 x=%0d", $time, x)) ##0 never;
  endproperty
  a6: assert property (p6) else $display("%0t a6 done", $time);

  property p8;
    int x, y;
    @(posedge clk) go |-> ((a ##1 (b, x = data, y = data1) ##1 c) and (d ##1 (1, x = data) ##0 (e == x))) ##1 (y == data3, $display("%0t s8 y=%0d", $time, y));
  endproperty
  a8: assert property (p8) $display("%0t a8 pass", $time);
    else $display("%0t a8 fail", $time);

  initial begin
    $assertvacuousoff;
    #80 $finish;
  end
endmodule
