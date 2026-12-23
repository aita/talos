// checkers: declaration, instances and the kinds of arguments
package pk;
  checker one_hot(logic [3:0] v, event clk = $inferred_clock, untyped rst = $inferred_disable);
    a1: assert property (@clk disable iff (rst) $onehot(v)) else $display("%0t %m: v=%b not one-hot", $time, v);
  endchecker : one_hot
endpackage

module top;
  import pk::*;
  bit clk, rst = 1;
  logic [3:0] v = 1;
  logic a = 0, b = 0;
  int n;
  always #5 clk = ~clk;
  default clocking @(posedge clk); endclocking
  default disable iff (rst);

  checker req_ack(sequence s, property p, untyped d, event c);
    c1: cover property (@c s) $display("%0t s matched d=%0d", $time, d);
    a2: assert property (@c p) else $display("%0t p failed", $time);
  endchecker

  checker count(input bit en, event c, output int cnt, output bit odd);
    default clocking @c; endclocking
    int k = 0;
    always_ff @c if (en) k <= k + 1;
    always_comb odd = k[0];
    assign cnt = k;
  endchecker

  one_hot h1(v);
  one_hot h2(.v(v), .clk(negedge clk), .rst(1'b0));
  pk::one_hot h3(v ^ 4'b0001, posedge clk, rst);
  sequence sq; a ##1 b; endsequence
  req_ack r1(sq, a |-> ##1 b, n, posedge clk);
  req_ack r2(.s(a ##2 b), .p(b |=> !b), .d(3), .c(posedge clk iff !rst));
  bit odd; int cnt;
  count c1(a | b, posedge clk, cnt, odd);

  always @(posedge clk) n <= n + 1;
  initial begin
    @(negedge clk) rst = 0;
    @(negedge clk) v = 2; a = 1;
    @(negedge clk) v = 3; a = 0; b = 1;
    @(negedge clk) v = 4; a = 1; b = 0;
    @(negedge clk) a = 0; b = 0;
    @(negedge clk) b = 1;
    @(negedge clk) b = 0;
    $display("cnt=%0d odd=%0d", cnt, odd);
    #1 $finish;
  end
endmodule
