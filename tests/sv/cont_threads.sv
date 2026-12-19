module top;
  int q[$];
  int seen[$];
  int total;
  task automatic producer(int n);
    int loc[$];
    for (int i = 0; i < n; i++) begin
      loc.push_back(i);
      #2 q.push_back(i * 10);
    end
    $display("t=%0t producer done, local size=%0d", $time, loc.size());
  endtask
  task automatic consumer(int n);
    int x;
    repeat (n) begin
      wait (q.size() > 0);
      x = q.pop_front();
      seen.push_back(x);
      $display("t=%0t got %0d", $time, x);
    end
  endtask
  initial begin
    fork
      producer(4);
      consumer(4);
    join
    total = seen.sum();
    $display("seen=%p total=%0d", seen, total);
    for (int k = 0; k < 3; k++) begin
      fork
        automatic int kk = k;
        automatic int z[$] = '{100};
        begin
          z.push_back(kk);
          #1 $display("child %0d z=%p", kk, z);
        end
      join_none
    end
    wait fork;
    $display("done");
  end
endmodule
