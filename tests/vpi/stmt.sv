// Design for the VPI test stmt_vpi.c: processes and statements as VPI
// objects, statement callbacks (cbStmt) in processes the JIT compiles,
// thread code and tasks, and cbError (IEEE 1800-2017 37.36-37.42, 38.36)
module top;
  int x = 0, y = 0;
  logic clk = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    x = x + 1;
    if (x > 12) y = y + x;
    else y = 0;
  end
  task automatic bump(input int n);
    #n;
    y = y + 100;
  endtask
  initial begin : main
    #1 x = 10;
    $stmt_show;
    #12;
    bump(3);
    $display("sv: %0t x %0d y %0d", $time, x, y);
    $stmt_off;
    #20 $display("sv: %0t x %0d y %0d", $time, x, y);
    $finish;
  end
endmodule
