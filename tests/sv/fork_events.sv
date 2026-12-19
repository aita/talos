module t;
  event go, done;
  logic [7:0] v = 0;
  initial begin
    fork
      begin #10 $display("a %0t", $time); end
      begin #5 $display("b %0t", $time); -> go; end
      begin @go $display("c %0t", $time); end
    join
    fork
      begin #3 $display("d %0t", $time); end
      begin #8 $display("e %0t", $time); end
    join_any
    $display("any %0t", $time);
    fork
      #2 v = 8'd7;
    join_none
    wait (v == 7);
    $display("v %0t", $time);
    #20 $display("end %0t", $time);
  end
endmodule
