// talos-only: time-consuming DPI tasks (Verilator 5.020 does not support them)
// exported tasks with array arguments (sized unpacked arrays: input, output, inout)
module top;
  import "DPI-C" context task c_fill(input int n);
  export "DPI-C" task sv_sum;
  export "DPI-C" task sv_scale;
  export "DPI-C" task sv_pairs;
  task sv_sum(input int a[4], output longint total);
    total = 0;
    foreach (a[i]) total += a[i];
    #3;
  endtask
  task sv_scale(inout int a[3], input int k);
    #2;
    foreach (a[i]) a[i] = a[i] * k;
  endtask
  task sv_pairs(input byte lo[0:1], output real r[2]);
    #1;
    r[0] = lo[0] + 0.5;
    r[1] = lo[1] + 0.25;
  endtask
  initial begin
    c_fill(5);
    $display("%0t done", $time);
    $finish;
  end
endmodule
