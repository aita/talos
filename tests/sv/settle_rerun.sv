// Combinational processes that must run only when an input changes: under
// --jit the settle pass after a clock edge must not run them again when the
// clock domain left their inputs unchanged.
module settle_rerun;
  reg clk = 0;
  reg [3:0] q = 0, p = 0;
  wire [3:0] y = q + 1;
  integer n1 = 0, n2 = 0, n3 = 0, n4 = 0, n5 = 0, n6 = 0;
  reg [3:0] z, w, s, acc = 0, lat;
  reg [31:0] t;
  integer f1;
  function [3:0] inc(input [3:0] a);
    inc = a + 1;
  endfunction
  function [3:0] addp(input [3:0] a);
    addp = a + p;   // reads p, which the caller is not sensitive to
  endfunction
  always @(posedge clk) q <= q + (p[0] ? 1 : 0);
  always @(posedge clk) p <= p + 1;
  always @(q) n1 = n1 + 1;
  always @(q) n2 = n2 + 1;
  always @* begin n3 = n3 + 1; z = q ^ 4'h5; end
  always @(y) n4 = n4 + 1;
  always @(z) n5 = n5 + q;
  always @(q) w = p;            // incomplete sensitivity list
  always @(q) t = $time;        // impure
  always @(q) acc = acc + q;    // reads its own output
  always @(q) s = addp(q);      // a function reading a global
  always @(q) lat = inc(q);     // idempotent
  always @(y) begin f1 = 0; case (y[1:0]) 0: f1 = 1; 1: f1 = 2; default: f1 = 3; endcase n6 = n6 + f1; end
  initial begin
    repeat (24) begin
      #5 clk = ~clk;
      if (clk) #1 $display("%0t q=%0d p=%0d w=%0d t=%0d acc=%0d s=%0d lat=%0d", $time, q, p, w, t, acc, s, lat);
    end
    $display("n1=%0d n2=%0d n3=%0d n4=%0d n5=%0d n6=%0d", n1, n2, n3, n4, n5, n6);
    $finish;
  end
endmodule
