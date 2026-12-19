// Per-thread automatic frames: concurrent calls of automatic tasks with
// timing, recursion across delays, fork-block automatic variables.
module top;
  int shared_cnt = 0;

  task automatic worker(input int id, input int d);
    int local_v;
    local_v = id * 10;
    #d;
    $display("%0t worker %0d local=%0d d=%0d", $time, id, local_v, d);
    #d;
    local_v = local_v + 1;
    shared_cnt++;
    $display("%0t worker %0d local=%0d", $time, id, local_v);
  endtask

  task automatic rec(input int n);
    int m;
    m = n * 2;
    if (n > 0) begin
      #1;
      rec(n - 1);
    end
    $display("%0t rec n=%0d m=%0d", $time, n, m);
  endtask

  task automatic get_val(input int a, output int r);
    fork
      begin #2 r = a + 100; end
    join
  endtask

  task automatic spawn(input int base);
    for (int j = 0; j < 2; j++) begin
      fork
        automatic int jj = j;
        begin #(jj + 1) $display("%0t spawn base=%0d jj=%0d", $time, base, jj); end
      join_none
    end
  endtask

  initial begin
    int r;
    fork
      worker(1, 3);
      worker(2, 5);
      worker(3, 1);
    join
    $display("cnt=%0d", shared_cnt);
    for (int i = 0; i < 3; i++) begin
      fork
        automatic int k = i;
        begin #(k + 1) $display("%0t fork k=%0d", $time, k); end
      join_none
    end
    #10;
    rec(3);
    get_val(7, r);
    $display("r=%0d", r);
    spawn(100);
    spawn(200);
    #5;
    $finish;
  end
endmodule
