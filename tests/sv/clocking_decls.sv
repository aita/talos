// sequence and property declarations in a clocking block (IEEE 1800-2017
// 14.3): clocked by the clocking event, referred to as cb.name
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [0:7] A = 8'b1101_0110;
  logic [0:7] B = 8'b0110_1011;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  wire a = A[i], b = B[i];
  clocking cb @(posedge clk);
    input a, b;
    sequence s_ab;
      a ##1 b;
    endsequence
    property p_ab(x);
      x |-> s_ab;
    endproperty
  endclocking
  a1: assert property (cb.p_ab(a)) $display("%0t a1 pass", $time); else $display("%0t a1 fail", $time);
  c1: cover property (cb.s_ab) $display("%0t c1 hit", $time);
  initial forever begin
    wait (cb.s_ab.triggered);
    $display("%0t triggered", $time);
    @(negedge clk);
  end
  always @(cb.s_ab) $display("%0t @cb.s_ab", $time);
  initial begin
    $assertvacuousoff;
    #80 $finish;
  end
endmodule
