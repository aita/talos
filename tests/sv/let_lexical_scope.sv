module top;
  int a = 1;
  int b = 10;
  function int f(int x); return x + 100; endfunction
  let la = a + b;
  let lf(x) = f(x) + a;
  let lg(y) = y * a;
  initial begin : blk
    int a = 2;
    $display("la=%0d", la);
    $display("lf=%0d", lf(5));
    // the actual argument is resolved where the let is used
    $display("lg=%0d", lg(a));
  end
  task t;
    int b;
    b = 1000;
    $display("t la=%0d", la);
  endtask
  initial begin
    #1 t;
    begin : inner
      int f;
      f = 7;
      $display("inner lf=%0d", lf(f));
    end
  end
endmodule
