// rejected: a final procedure holds only the statements of a function: no
// task call (IEEE 1800-2017 9.2.3)
module top;
  task t;
  endtask
  final begin : blk
    t;
  end
endmodule
