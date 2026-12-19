// disable of named blocks from fork branches and other processes, named
// forks, tasks (also as an early return), hierarchical names; repeat
// counters after a disable or a return from inside a repeat loop
module t;
  int n;
  task automatic wait_t(int d);
    #d $display("wait_t %0d done %0t", d, $time);
  endtask
  task early(input int x, output int y);
    y = 1;
    if (x > 0) disable early;
    y = 2;
  endtask
  task timed_early(input int x, output int y);
    y = 10;
    #1;
    if (x > 0) disable timed_early;
    y = 20;
  endtask
  task automatic rpt_ret();
    repeat (5) begin #1; return; end
  endtask
  initial begin
    // 1: disable an enclosing block from a fork branch
    begin : b1
      fork
        begin #10 $display("b1 branch A not printed"); end
        begin #2 disable b1; end
      join
      $display("b1 not printed");
    end
    $display("1 after b1 %0t", $time);
    // 2: watchdog: another process disables this block
    begin : b2
      wait_t(100);
      $display("b2 not printed");
    end
    $display("2 after b2 %0t", $time);
    // 3: disable a task from outside
    fork
      wait_t(50);
      #3 disable wait_t;
    join
    $display("3 after task disable %0t", $time);
    // 4: disable task as an early return
    early(1, n); $display("4 early y=%0d", n);
    early(0, n); $display("4 early y=%0d", n);
    timed_early(1, n); $display("4 timed y=%0d %0t", n, $time);
    // 5: repeat counters after a disable / a return inside repeat
    n = 0;
    repeat (3) begin
      begin : b5
        repeat (4) begin #1; n++; disable b5; end
      end
    end
    $display("5 n=%0d", n);
    n = 0;
    repeat (3) begin rpt_ret(); n++; end
    $display("5 ret n=%0d", n);
    // 6: join_none children inside a disabled block are killed
    begin : b6
      fork
        begin #5 $display("b6 child not printed"); end
      join_none
      #1 disable b6;
    end
    #10 $display("6 after b6 %0t", $time);
    // 7: named fork disabled from outside
    fork : f7
      #5 $display("f7 not printed");
      #6 $display("f7 not printed 2");
    join_none
    #1 disable f7;
    #10 $display("7 after f7 %0t", $time);
    $finish;
  end
  initial begin
    #5 disable b2;
  end
endmodule
