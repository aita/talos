// a fork branch writes an automatic variable of the forking task that the
// task waits on: the waiting thread sees the value written by the
// still-running branch
class Sel;
  task run();
    process p;
    int n;
    fork
      begin
        p = process::self();
        n = 7;
        $display("%0t child started", $time);
        #5 $display("%0t child done", $time);
      end
    join_none
    wait (p != null);
    $display("%0t parent sees the process, n=%0d", $time, n);
  endtask
endclass
module top;
  task automatic t();
    int flag;
    fork
      begin
        #2 flag = 3;
        #1;
      end
    join_none
    wait (flag != 0);
    $display("%0t task sees flag=%0d", $time, flag);
  endtask
  initial begin
    Sel s = new;
    s.run();
    t();
  end
endmodule
