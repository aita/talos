// events declared as class properties: ->obj.e, @(obj.e), wait(obj.e.triggered)
// (same output as Verilator 5.020)
class Chan;
  event done;
  event go;
  int n;
  task wait_go(); @(go); n++; endtask
  function void fire(); -> done; endfunction
endclass
module t;
  Chan c;
  event me;
  initial begin
    c = new;
    fork
      begin @(c.done); $display("%0t done seen", $time); end
      begin wait (c.done.triggered); $display("%0t done.triggered", $time); end
      begin c.wait_go(); $display("%0t go seen n=%0d", $time, c.n); end
      begin #12; wait (c.done.triggered); $display("%0t late wait", $time); end
      begin wait (me.triggered); $display("%0t me.triggered", $time); end
    join_none
    #5 c.fire();
    #5 -> c.go;
    #2 $display("%0t trig now? %0d", $time, c.done.triggered);
    #3 -> me;
    #1 -> c.done;
    #1 $finish;
  end
endmodule
