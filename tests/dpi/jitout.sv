// DPI calls with output / inout / array arguments and DPI import tasks in
// processes the JIT compiles (the call itself is evaluated by the
// interpreter, compare --jit-report); results must not depend on the engine
module top;
  import "DPI-C" function void c_split(input int a, output int hi, output byte lo);
  import "DPI-C" function int c_sum4(input int a[4]);
  import "DPI-C" function int c_inc(inout int x);
  import "DPI-C" function int c_scale(input real r, output real o);
  import "DPI-C" task c_step(input int a, output int r);
  import "DPI-C" function void c_fill(output bit [7:0] v[3], input int k);
  logic clk = 0;
  int cnt = 0, hi, st, acc = 0, x = 0, sum = 0, comb, lsum = 0;
  byte lo;
  real rr = 1.5, ro;
  int arr[4];
  bit [7:0] f[3];
  always #1 clk = ~clk;
  // a clock domain member: outputs written in the middle of the process
  always_ff @(posedge clk) begin
    c_split(cnt, hi, lo);
    arr[cnt % 4] <= cnt + hi;
    acc <= acc + hi * 7 + lo;
    cnt <= cnt + 1;
  end
  always @(posedge clk) begin
    sum = c_sum4(arr) + c_inc(x);
    c_step(cnt, st);
    c_fill(f, cnt);
    if (c_scale(rr, ro) > 0) x = x + 2;
    lsum <= lsum + sum + st + f[0] + f[2];
  end
  // combinational: the outputs of the call are its results
  always_comb begin
    int h;
    byte l;
    c_split(cnt * 3, h, l);
    comb = h + l;
  end
  // (on the falling edge: no race with the processes above)
  always @(negedge clk) begin
    rr = ro;
    if (cnt == 3000) begin
    $display("acc %0d hi %0d lo %0d sum %0d st %0d x %0d", acc, hi, lo, sum, st, x);
    $display("lsum %0d f %0d %0d %0d rr %0.3f comb %0d", lsum, f[0], f[1], f[2], rr, comb);
    $finish;
    end
  end
endmodule
