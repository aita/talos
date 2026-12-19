// talos-only: exported functions and tasks whose formals are named like C keywords or the export stubs' locals (Verilator 5.020 generates C++ that does not compile for the keywords)
module top;
  import "DPI-C" context task c_names(input int p, output int q);

  export "DPI-C" function sv_kw;
  export "DPI-C" function sv_locals;
  export "DPI-C" task sv_task_kw;

  function int sv_kw(input int char, input real float, input longint long, output int double, input byte short);
    double = char + int'(float) + int'(long) + short;
    return double * 2;
  endfunction
  function int sv_locals(input int p, input int r, output int talos_p_);
    talos_p_ = p - r;
    return p * r;
  endfunction
  task sv_task_kw(input int sizeof, output int volatile);
    #1 volatile = sizeof + 1;
  endtask

  initial begin
    int q;
    c_names(4, q);
    $display("names: %0d at %0t", q, $time);
    $finish;
  end
endmodule
