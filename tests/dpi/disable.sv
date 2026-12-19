// talos-only: time-consuming DPI tasks (Verilator 5.020 does not support them)
// the disable protocol (IEEE 1800-2017 §35.9): disabling an imported task
// suspended in an exported task makes the exported task return 1; C sees
// svIsDisabledState(), acknowledges with svAckDisabledState() and returns 1
module top;
  import "DPI-C" context task c_worker(input int id, input int n);
  import "DPI-C" context task c_rude();
  export "DPI-C" task sv_wait;
  export "DPI-C" function sv_now;
  task sv_wait(input int t);
    #t;
  endtask
  function int sv_now();
    return $time;
  endfunction
  initial begin
    fork
      c_worker(1, 5);
      c_worker(2, 2);
    join_none
    #25 disable fork;
    $display("%0t fork disabled", $time);
    fork
      begin : b
        c_rude();
      end
    join_none
    #5 disable fork;
    $display("%0t second fork disabled", $time);
    fork
      c_worker(3, 1);
    join
    $display("%0t done", $time);
    $finish;
  end
endmodule
