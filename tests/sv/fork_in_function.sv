// fork ... join_none inside functions, join / join_any waiting only for the
// children of their own fork, disable fork run from non-suspending code
module top;


  class Worker;
    static int log_q[$];
    int id;
    function new(int id); this.id = id; endfunction
    // a function that starts background threads
    function void start(int n);
      int k = n * 10;
      fork
        begin
          #(n) $display("%0t: worker %0d branch a k=%0d", $time, id, k);
          log_q.push_back(id);
        end
        #(n + 1) $display("%0t: worker %0d branch b", $time, id);
      join_none
      k = k + 1; // the branches see the variable as it is when the function returns
    endfunction
  endclass

  function automatic void kill_kids();
    disable fork;
  endfunction

  Worker w1, w2;
  initial begin
    w1 = new(1);
    w2 = new(2);
    w1.start(1);
    w2.start(2);
    $display("%0t: started", $time);
    // a join_none child that outlives the join below
    fork
      #100 $display("%0t: long child (must not be seen)", $time);
    join_none
    // join waits only for its own branches
    fork
      #5 $display("%0t: joined branch", $time);
    join
    $display("%0t: after join", $time);
    fork
      #1 $display("%0t: any 1", $time);
      #3 $display("%0t: any 3", $time);
    join_any
    $display("%0t: after join_any", $time);
    kill_kids();
    #10 $display("%0t: log=%p", $time, Worker::log_q);
    $finish;
  end
endmodule
