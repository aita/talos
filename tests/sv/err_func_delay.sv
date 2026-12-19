// rejected: a function executes in zero time: no timing control (IEEE 1800-2017 13.4)
module top;
  function integer f(input a);
    #1 f = a;
  endfunction
  initial $display(f(1));
endmodule
