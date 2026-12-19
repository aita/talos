// context imports in several instances: svGetScope, svSetScope, user data
package util;
  import "DPI-C" context function void c_scope_name();
  function automatic void where();
    c_scope_name();
  endfunction
endpackage

module leaf #(parameter int ID = 0);
  import "DPI-C" context function void c_where();
  import "DPI-C" context function int c_accum(input int v);
  export "DPI-C" function sv_id;
  export "DPI-C" function sv_set;
  int value = 0;
  function int sv_id();
    return ID;
  endfunction
  function void sv_set(input int v);
    value = v;
  endfunction
  task run();
    int r;
    c_where();
    r = c_accum(ID);
    r = c_accum(ID * 10);
    $display("%m: accum %0d", r);
  endtask
endmodule

module top;
  import util::*;
  import "DPI-C" context function void c_poke(input string path, input int v);
  import "DPI-C" function string c_version();
  leaf #(1) a();
  leaf #(2) b();
  initial begin
    a.run();
    b.run();
    a.run();
    c_poke("b", 55);
    c_poke("a", 66);
    c_poke("nope", 1);
    $display("values %0d %0d", a.value, b.value);
    $display("version %s", c_version());
    where();
    $finish;
  end
endmodule
