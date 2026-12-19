// IEEE 1800-2017 11.4.12.1: a zero replication is ignored inside a
// concatenation that has another operand of positive size
module top;
  parameter P = 0;
  logic [7:0] a = 8'hA5, y;
  logic [3:0] n = 4'h3;
  initial begin
    y = {{0{a}}, n};
    $display("%h", y);
    $display("%b", {n, {P{a}}, 2'b10});
    $display("%0d", $bits({{0{a}}, a}));
    $display("%h", {2{ {0{n}}, n }});
  end
endmodule
