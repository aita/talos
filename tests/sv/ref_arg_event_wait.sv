// Event controls and wait statements on `ref` formals of a task wait on
// the actual: `@(posedge clk)` with `ref logic clk` (as in
// common_verification's rand_wait), `wait (n == 7)` and `@(n)`, also with
// a continuously assigned actual and from a package task.
package p;
  task automatic cycles(input int unsigned k, ref logic clk);
    repeat (k) @(posedge clk);
  endtask
endpackage
module t;
  logic c0 = 0, clk;
  int cnt = 0;
  assign clk = c0;
  always #5 c0 = ~c0;
  always @(posedge c0) cnt++;
  task automatic w(ref int n, ref logic c);
    wait (n == 7);
    $display("w1 %0t", $time);
    @(c);
    $display("w2 %0t", $time);
    @(n);
    $display("w3 %0t n=%0d", $time, n);
  endtask
  initial begin
    p::cycles(3, clk);
    $display("a %0t", $time);
    p::cycles(2, c0);
    $display("b %0t", $time);
    w(cnt, c0);
    $finish;
  end
endmodule
