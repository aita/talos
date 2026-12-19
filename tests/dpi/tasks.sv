// talos-only: time-consuming DPI tasks (Verilator 5.020 does not support them)
// imported tasks consuming time through exported tasks (C runs as a coroutine)
module bus;
  logic clk = 0;
  always #5 clk = ~clk;
  int mem;
endmodule

module master #(parameter int ID = 0);
  import "DPI-C" context task c_master(input int id, input int n, output int sum);
  export "DPI-C" task sv_delay;
  export "DPI-C" task sv_wait_clk;
  export "DPI-C" task sv_read;
  export "DPI-C" task sv_write;
  export "DPI-C" function sv_now;
  task sv_delay(input int n);
    #n;
  endtask
  task sv_wait_clk(input int n);
    repeat (n) @(posedge top.u_bus.clk);
  endtask
  task sv_read(output int v);
    v = top.u_bus.mem;
  endtask
  task sv_write(input int v);
    top.u_bus.mem = v;
  endtask
  function int sv_now();
    return $time;
  endfunction
  int sum;
  initial begin
    c_master(ID, 3, sum);
    $display("%0t %m: sum %0d", $time, sum);
  end
endmodule

module top;
  import "DPI-C" context task c_quick(input int x, output int y);
  import "DPI-C" context task c_nest(input int depth);
  export "DPI-C" function sv_tick_fn;
  export "DPI-C" task sv_outer;
  export "DPI-C" function sv_now;
  function int sv_tick_fn(input int x);
    return x * 2;
  endfunction
  function int sv_now();
    return $time;
  endfunction
  task sv_outer(input int depth);
    #2;
    c_nest(depth);
  endtask
  bus u_bus();
  master #(1) m1();
  master #(2) m2();
  int y;
  initial begin
    c_quick(20, y);
    $display("%0t quick %0d", $time, y);
    #100;
    c_nest(3);
    $display("%0t nest done", $time);
    fork
      begin
        #1;
        c_quick(1, y);
        $display("%0t fork quick %0d", $time, y);
      end
      c_nest(1);
    join
    $display("%0t end", $time);
    $finish;
  end
endmodule
