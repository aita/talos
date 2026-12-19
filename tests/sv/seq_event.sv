// event control on a named sequence: @seq resumes at each end point of a
// match (IEEE 1800-2017 9.4.2.4)
module top;
  logic clk = 0, a = 0, b = 0;
  int n = 0;
  sequence s1;
    @(posedge clk) a ##1 b;
  endsequence
  sequence s2(x, y);
    @(posedge clk) x ##2 y;
  endsequence
  always #5 clk = ~clk;
  initial begin
    #2 a = 1;
    #10 b = 1;
    #20 a = 0;
    #20 b = 0;
  end
  initial forever begin
    @s1 n++;
    $display("%0t s1 match %0d", $time, n);
  end
  initial begin
    @(s2(a, b)) $display("%0t s2 match", $time);
    #60 $finish;
  end
endmodule
