// Upward name referencing of a task or function (IEEE 1800-2017 23.8): a
// subroutine not found in the module is searched in the instantiating
// modules, by name in each enclosing instance scope.
module leaf;
  initial #1 begin
    show(get());
    top.show(1);
  end
endmodule
module mid;
  function int get(); return 22; endfunction
  leaf l();
endmodule
module top;
  task show(input int v); $display("show %0d from %m", v); endtask
  function int get(); return 11; endfunction
  mid m();
endmodule
