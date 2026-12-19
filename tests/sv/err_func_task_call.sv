// rejected: a function cannot enable a task (IEEE 1800-2017 13.4)
module top;
  integer y;
  task t;
  endtask
  function integer f(input a);
    begin : blk
      t;
      f = 0;
    end
  endfunction
  initial y = f(1);
endmodule
