// every activation of a fork gets new objects for the automatic events
// declared in the fork's declaration part (an initializer aliases instead)
module t;
  int hits[3];
  event shared;
  task automatic worker(int id);
    fork
      event done;
      int tag = id * 10;
      begin
        @done;
        hits[id] += 1;
        $display("%0t worker %0d woke tag %0d", $time, id, tag);
      end
      begin
        #(id + 1) -> done;
      end
    join
  endtask
  initial begin
    fork
      worker(0);
      worker(1);
      worker(2);
    join
    $display("hits %0d %0d %0d", hits[0], hits[1], hits[2]);
    for (int i = 0; i < 3; i++) begin
      fork
        automatic int k = i;
        automatic event e;
        automatic event ea[2];
        automatic event al = shared;
        begin @e $display("%0t loop %0d", $time, k); end
        begin #(5 - k) -> e; end
        begin @(ea[1]) $display("%0t loop ea %0d", $time, k); end
        begin #(10 + k) -> ea[1]; end
        begin @al $display("%0t loop alias %0d", $time, k); end
      join_none
    end
    #20 -> shared;
    wait fork;
    $display("done %0t", $time);
  end
endmodule
