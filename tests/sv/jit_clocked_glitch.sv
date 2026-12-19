// Assignments in a clocked block that change a variable only for a moment
// (x = 5; ... x = 0; or two non-blocking assignments) wake its readers, even
// though its value at the end of the time step is the old one; assigning the
// value it already has wakes nobody. With --jit the clocked block is
// compiled: readers the interpreter runs (real arithmetic), readers settled
// after the clock edge that never ran (=== tells), and both kinds of
// assignment must give the same results.
module t;
  reg clk = 0;
  reg [3:0] cnt = 0;
  reg [3:0] q;              // clocked, stays x
  reg [3:0] x = 0;          // blocking: 0, 5 for a moment, 0 again
  reg [3:0] y = 3;          // blocking: assigned 3 twice, never changes
  reg [99:0] w;             // blocking, wide: x, 7 for a moment, x again
  reg [3:0] m [0:3];        // blocking, array element: x, 2 for a moment, x again
  reg [3:0] e = 1;          // blocking, only once cnt > 2: 1, 0, 1
  reg [3:0] n = 0;          // non-blocking: 0, 4 for a moment, 0 again
  reg [3:0] z = 6;          // non-blocking: assigned 6 twice
  real rx = 0, ry = 0, re = 0, rn = 0, rz = 0;
  reg sw, sm;
  // (another clock domain: this one never runs a fast version)
  always @(negedge clk) begin
    q <= q + 1;
    w = 100'd7;
    m[1] = 4'd2;
    w = {100{q[0]}};
    m[1] = q;
  end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    x = 4'd5;
    y = 4'd3;
    x = 4'd0;
    y = cnt[3] ? 4'd1 : 4'd3;
    if (cnt > 2) begin e = 4'd0; e = 4'd1; end
    n <= 4'd4;
    n <= 4'd0;
    z <= 4'd6;
    z <= 4'd6;
  end
  always @* rx = rx + x + 1.0;
  always @* ry = ry + y + 1.0;
  always @* re = re + e + 1.0;
  always @* rn = rn + n + 1.0;
  always @* rz = rz + z + 1.0;
  always @* sw = (w === 100'bx);
  always @* sm = (m[1] === 4'bx);
  integer i;
  initial begin
    // (enough clock cycles for compiled code to run, not the interpreter)
    for (i = 0; i < 40; i = i + 1) begin
      #1 clk = 1;
      #1 clk = 0;
      if (i < 4 || i % 8 == 7) $display("%0d rx=%0.0f ry=%0.0f re=%0.0f rn=%0.0f rz=%0.0f sw=%b sm=%b",
               cnt, rx, ry, re, rn, rz, sw, sm);
    end
    $finish;
  end
endmodule
