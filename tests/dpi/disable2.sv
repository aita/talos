// talos-only: time-consuming DPI tasks (Verilator 5.020 does not support them)
// the disable notification (IEEE 1800-2017 35.9) for every way of disabling an
// import task that is suspended in an exported task: disabling the named block
// that called it, disabling a task that called it, and disabling the thread
module top;
  import "DPI-C" context task c_worker(input int id, input int n);
  export "DPI-C" task sv_wait;
  export "DPI-C" function sv_now;
  task sv_wait(input int t);
    #t;
  endtask
  function int sv_now();
    return $time;
  endfunction
  task automatic run(input int id);
    c_worker(id, 5);
  endtask
  initial begin
    // disable <block>: the process that called the import continues after it
    fork
      begin : blk
        c_worker(1, 5);
        $display("%0t not reached (1)", $time);
      end
    join_none
    #25 disable blk;
    $display("%0t block disabled", $time);
    // disable <task>: same, through a task frame
    fork
      run(2);
    join_none
    #25 disable run;
    $display("%0t task disabled", $time);
    // a plain disable of the block the calling process is in, from another process
    fork
      begin : blk2
        c_worker(3, 5);
      end
      begin
        #15 disable blk2;
      end
    join
    $display("%0t done", $time);
    $finish;
  end
endmodule
