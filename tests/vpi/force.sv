// Design for the VPI force test (force_vpi.c): VPI forces and releases of
// variables written by an always_ff, an always_comb, a continuous
// assignment and a process that calls a system task, and of a net; values
// seen by readers, $display and cbValueChange, during the force and after
// the release. Compiled code (the JIT, the default engine) writes these
// variables, so the force must switch their writers back to the interpreter.
module top;
  logic clk = 0, clk2 = 0;
  logic [7:0] d = 0;
  logic [7:0] q = 0;        // always_ff
  logic [7:0] c;            // always_comb
  logic [7:0] v;            // continuous assignment to a variable
  wire [7:0] n;             // net
  logic [7:0] b = 0;        // blocking writes around a system task
  logic [7:0] p = 0;        // vpi_put_value (no force)
  // readers
  logic [7:0] rq, rc, rn;
  wire [7:0] rv = v + 8'd1;
  logic [7:0] qq = 0;       // a flop reading a forced variable
  always_ff @(posedge clk) q <= d;
  always_comb c = d + 8'd1;
  assign v = d ^ 8'h0f;
  assign n = d ^ 8'hf0;
  always_comb rq = q + 8'd100;
  always_comb rc = c + 8'd100;
  always_comb rn = n + 8'd100;
  // (another clock: clock domains of their own, still compiled when the
  // force comes from the system task)
  always_ff @(posedge clk2) qq <= q;
  always @(posedge clk2) begin
    b = d;
    if (d == 8'd7) $force_b;
    b = d + 8'd1;
  end
  always_ff @(posedge clk) p <= d;
  always @(negedge clk)
    $display("%0t q=%h c=%h v=%h n=%h b=%h p=%h rq=%h rc=%h rv=%h rn=%h qq=%h", $time, q, c, v, n, b, p, rq, rc, rv, rn, qq);
  initial begin
    #2;
    forever begin
      #5 clk2 = 1;
      #5 clk2 = 0;
    end
  end
  initial begin
    repeat (16) begin
      #5 clk = 1;
      #5 clk = 0;
      d = d + 8'd1;
    end
    #1 $finish;
  end
endmodule
