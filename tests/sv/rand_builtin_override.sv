// randomize() is built-in and cannot be overridden (18.6.1)
class A;
  rand int b;
  function int randomize();
    return 1;
  endfunction
endclass
module t;
  initial $display("x");
endmodule
