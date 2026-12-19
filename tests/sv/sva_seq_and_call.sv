// sequence and inside a concatenation (the composite ends with the later
// operand, IEEE 1800-2017 16.9.5) and a function call in a sequence
// expression
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic a = 0, b = 0, c = 0, d = 0, e = 0;
  function automatic bit both(logic x, logic y);
    return x && y;
  endfunction
  // the composite matches when the later of the two operands ends
  c1: cover property (@(posedge clk) a ##0 ((b ##1 c) and (##2 d)) ##1 e)
    $display("%0t c1", $time);
  c2: cover property (@(posedge clk) both(a, b) ##1 c)
    $display("%0t c2", $time);
  initial begin
    #10 a = 1; b = 1;            // 15: a, b
    #10 a = 0; b = 0; c = 1;     // 25: c
    #10 c = 0; d = 1;            // 35: d (and ends)
    #10 d = 0; e = 1;            // 45: e -> c1 at 45
    #10 e = 0; a = 1; b = 1;     // 55: a, b
    #10 a = 0; b = 0; c = 1;     // 65: c
    #10 c = 0;                   // 75: no d: no c1
    #10 e = 1;
    #10 $finish;
  end
endmodule
