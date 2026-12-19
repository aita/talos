// expect statements: one attempt from the next clock tick; the process waits
// (IEEE 1800-2017 16.17)
module top;
  logic clk = 0, a = 0, b = 0;
  always #5 clk = ~clk;
  initial begin
    #1 a = 1;
    #10 b = 1;
  end
  initial begin
    expect (@(posedge clk) a ##1 b) $display("%0t pass 1", $time); else $display("%0t fail 1", $time);
    $display("%0t after 1", $time);
    expect (@(posedge clk) a ##1 !b) $display("%0t pass 2", $time); else $display("%0t fail 2", $time);
    $display("%0t after 2", $time);
    expect (@(posedge clk) b);
    $display("%0t after 3", $time);
    $finish;
  end
endmodule
