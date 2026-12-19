module t;
  reg [3:0] c = 0;
  initial begin
    #1.4 c = 1;
    #1.6 c = 2;
    $display("%t %d %f c=%0d", $time, $time, $realtime, c);
    #2.5 $display("%t c=%0d", $realtime, c);
    $printtimescale;
  end
endmodule
