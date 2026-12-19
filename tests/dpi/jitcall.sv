// DPI import functions called from processes the JIT compiles (clocked and
// combinational processes call the C function directly, compare
// tests/dpi/jitcall.c); the results must not depend on the engine
module top;
  import "DPI-C" function int c_mix(input int a, input int b);
  import "DPI-C" function longint c_wide(input longint a, input byte k);
  import "DPI-C" function real c_half(input real x);
  logic clk = 0;
  int acc = 0, cnt = 0;
  longint wide = 1;
  real h = 100.0;
  int comb;
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    acc <= c_mix(acc, cnt) & 32'hffff;
    wide <= c_wide(wide, byte'(cnt));
    h <= c_half(h) + 1.0;
    cnt <= cnt + 1;
  end
  always_comb comb = c_mix(cnt, 7) + c_mix(1, 2);
  always_ff @(posedge clk) if (cnt == 1000) begin
    $display("acc %0d wide %0d h %0.4f comb %0d", acc, wide, h, comb);
    $finish;
  end
endmodule
