module top;
  logic a = 0, b = 0;
  int n = 0;
  // glitch: a and b toggle in the same time step; only settled values count
  wire c = a ^ b;
  assert #0 (c == 0) else $error("c=%0d a=%0d b=%0d", c, a, b);
  cover final (a) n++;
  always_comb begin
    a0: assert final (a == b) $display("pass final a=%0d b=%0d", a, b); else $display("fail final a=%0d b=%0d", a, b);
  end
  initial begin
    #1 a = 1; b = 1;
    #1 a = 0;
    #1 b = 0;
    #1 $display("n=%0d", n);
    $finish;
  end
endmodule
