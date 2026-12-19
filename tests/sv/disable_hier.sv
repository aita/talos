// disable of a block and a task in another module instance
module sub;
  initial begin : run
    forever #3 $display("sub tick %0t", $time);
  end
  task automatic long_t();
    #100 $display("long_t not done");
  endtask
endmodule
module t;
  sub u();
  initial begin
    fork
      u.long_t();
    join_none
    #10 disable u.run;
    #2 disable u.long_t;
    wait fork;
    $display("done %0t", $time);
  end
endmodule
