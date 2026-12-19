// exported functions called from C
module top;
  import "DPI-C" context function int c_calls(input int n);
  import "DPI-C" context function int c_lvec();
  import "DPI-C" context function longint c_fact(input int n);
  import "DPI-C" context function void c_log_many(input int n);
  import "DPI-C" context function int c_count3();

  export "DPI-C" function sv_add;
  export "DPI-C" function sv_split;
  export "DPI-C" function sv_bump;
  export "DPI-C" function sv_scale;
  export "DPI-C" function sv_name;
  export "DPI-C" function sv_vec;
  export "DPI-C" function sv_lvec;
  export "DPI-C" function sv_fact;
  export "DPI-C" function sv_parity;
  export "DPI-C" c_alias_of_sv_mul = function sv_mul;
  export "DPI-C" function sv_log;
  export "DPI-C" function sv_counter;

  int count = 0;

  function int sv_add(input int a, input int b);
    return a + b;
  endfunction
  function void sv_split(input int x, output int hi, output int lo);
    hi = x >> 16;
    lo = x & 16'hffff;
  endfunction
  function void sv_bump(inout int x);
    x = x * 10 + 1;
  endfunction
  function real sv_scale(input real x, input real k);
    return x * k;
  endfunction
  function string sv_name(input int i);
    case (i)
      0: return "zero";
      1: return "one";
      default: return $sformatf("n%0d", i);
    endcase
  endfunction
  function void sv_vec(input bit [69:0] a, output bit [69:0] b);
    b = ~a;
  endfunction
  function void sv_lvec(input logic [35:0] a, output logic [35:0] b);
    b = a;
  endfunction
  function longint sv_fact(input int n);
    return c_fact(n);
  endfunction
  function bit sv_parity(input bit [69:0] a);
    return ^a;
  endfunction
  function int sv_mul(input int a, input int b);
    return a * b;
  endfunction
  function void sv_log(input string msg);
    $display("SV log: %s", msg);
  endfunction
  function int sv_counter();
    count++;
    return count;
  endfunction

  int r;
  initial begin
    r = c_calls(41);
`ifndef VERILATOR
    r = c_lvec();  // 4-state values; Verilator is 2-state
`endif
    $display("fact(10) = %0d", c_fact(10));
    c_log_many(3);
    r = c_count3();
    $display("counter %0d %0d", r, count);
    $finish;
  end
endmodule
