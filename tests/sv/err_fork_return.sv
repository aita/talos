// rejected: return inside fork-join (IEEE 1800-2017 9.3.2)
module top;
  task t;
    fork
      #1;
      return;
    join_none
  endtask
endmodule
