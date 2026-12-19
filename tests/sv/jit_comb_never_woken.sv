// An always @* whose inputs never change from their initial x never runs
// (it waits for a change); with --jit it must not run in the settle pass
// after each clock either. Visible through operators that turn x into known
// values (===, !==). Assignments that change a value only for a moment (two
// non-blocking assignments to a variable, two blocking ones in an always @*)
// do wake it.
module t;
  reg clk = 0;
  reg [3:0] q;            // clocked, stays x (x + 1 is x)
  reg [3:0] r;            // clocked, becomes known after the third clock
  reg [7:0] mem [0:3];    // never written
  reg [3:0] cnt = 0;
  reg [3:0] g;            // clocked: x, 1 for a moment on every clock, x again
  reg [3:0] t;            // x, 0 for a moment once r is known, x again
  reg seen_q, seen_r, seen_m, both, seen_g, seen_t;
  always @(posedge clk) q <= q + 1;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    if (cnt == 2) r <= 4'd5;
    else if (cnt > 2) r <= r + 1;
  end
  always @(posedge clk) begin g <= 4'd1; g <= q; end
  always @* begin t = r & 4'd0; t = q; end
  always @* seen_g = (g === 4'bx);
  always @* seen_t = (t === 4'bx);
  always @* seen_q = (q === 4'bxxxx);
  always @* seen_r = (r === 4'bxxxx);
  always @* seen_m = (mem[1] !== 8'bx);
  always @* both = (q === 4'bx) || (r === 4'd6);
  initial begin
    repeat (6) begin
      #1 clk = 1;
      #1 clk = 0;
      $display("%0d q=%b r=%b seen_q=%b seen_r=%b seen_m=%b both=%b seen_g=%b seen_t=%b",
               cnt, q, r, seen_q, seen_r, seen_m, both, seen_g, seen_t);
    end
    $finish;
  end
endmodule
