primitive dff(q, clk, d);
  output q; reg q;
  input clk, d;
  initial q = 1'b0;
  table
  // clk  d : q : q+
     r    0 : ? : 0;
     r    1 : ? : 1;
     (0x) 1 : 1 : 1;
     (0x) 0 : 0 : 0;
     (?0) ? : ? : -;
     (1x) ? : ? : -;
     ?  (??) : ? : -;
  endtable
endprimitive
primitive latch(q, en, d);
  output q; reg q;
  input en, d;
  table
    1 0 : ? : 0;
    1 1 : ? : 1;
    0 ? : ? : -;
  endtable
endprimitive
primitive srff(q, s, r);
  output q;
  input s, r;
  reg q;
  table
    1 0 : ? : 1;
    0 1 : ? : 0;
    0 0 : ? : -;
    1 1 : ? : x;
  endtable
endprimitive
module t;
  reg clk, d, en, s, r;
  wire q, ql, qs;
  wire [1:0] qa;
  dff f1(q, clk, d);
  latch l1(ql, en, d);
  srff s1(qs, s, r);
  dff #1 fa1(qa[1], clk, d);
  dff #(2) fa0(qa[0], clk, ~d);
  initial begin
    $monitor("%0t clk=%b d=%b q=%b en=%b ql=%b s=%b r=%b qs=%b qa=%b", $time, clk, d, q, en, ql, s, r, qs, qa);
    clk = 0; d = 0; en = 0; s = 0; r = 0;
    #5 d = 1;
    #5 clk = 1;
    #5 clk = 0; en = 1;
    #5 d = 0;
    #5 en = 0; s = 1;
    #5 d = 1; s = 0;
    #5 clk = 1; r = 1;
    #5 clk = 1'bx; s = 1;
    #5 clk = 0; s = 0; r = 0;
    #5 $finish;
  end
endmodule
