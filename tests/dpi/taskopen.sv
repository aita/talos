// talos-only: time-consuming DPI tasks (Verilator 5.020 does not support them)
// exported tasks with open array arguments (35.5.6.1): C passes on the
// svOpenArrayHandle it got from the import that calls the export
module top;
  import "DPI-C" context task c_open(input int a[], inout byte b[], output real r[]);
  export "DPI-C" task sv_osum;
  export "DPI-C" task sv_oscale;
  export "DPI-C" task sv_ofill;
  task sv_osum(input int a[], output int total);
    total = 0;
    #2;
    $display("%0t sv_osum: %0d elements", $time, a.size());
    foreach (a[i]) total += a[i] * (i + 1);
  endtask
  task sv_oscale(inout byte b[], input int k);
    #3;
    foreach (b[i]) b[i] = b[i] * k;
    $display("%0t sv_oscale: %p", $time, b);
  endtask
  task sv_ofill(output real r[]);
    r = new[3];
    #1;
    foreach (r[i]) r[i] = i + 0.5;
  endtask
  int a[4] = '{1, 2, 3, 4};
  byte b[0:2] = '{-1, 5, 7};
  real r[2:0];
  initial begin
    c_open(a, b, r);
    $display("%0t done: b %p r %p", $time, b, r);
    $finish;
  end
endmodule
