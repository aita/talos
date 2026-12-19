`timescale 1ns/1ps
module sub;
  initial begin
    #2.25 $display("sub %t %0t %d %0d %f", $realtime, $time, $time, $stime, $realtime);
    $printtimescale;
  end
endmodule
`timescale 10ns/1ns
module other;
  initial begin
    #0.123456 $display("other %t %d %f", $realtime, $time, $realtime);
    #1 $display("other %t %d %f", $realtime, $time, $realtime);
    $printtimescale;
    $printtimescale(t.s);
  end
endmodule
`timescale 1ns/1ps
module t;
  sub s();
  other o();
  initial begin
    #1.5 $display("%t", $realtime);
    $display("%t|%0t|%d|%f", $time, $time, $time, $realtime);
    #10ns $display("lit %t", $realtime);
    #1.0001 $display("p %t %f", $realtime, $realtime);
    #(0.5) $display("q %t", $realtime);
    $timeformat(-9, 3, " ns", 15);
    $display("[%t] [%t]", $realtime, $time);
    $timeformat(-6, 2, "us", 0);
    $display("[%t] [%t] [%10t]", $realtime, $time, $time);
    $timeformat(-12, 0, "", 20);
    $display("[%t]", $time);
    $printtimescale;
    $printtimescale(o);
    $finish;
  end
endmodule
