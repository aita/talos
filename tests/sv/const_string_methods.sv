// string methods in constant expressions (parameters, constant functions)
module t;
  parameter string str = "Hello";
  parameter byte c1 = str.getc(1);
  parameter byte c5 = str.getc(5);
  parameter string up = str.toupper();
  parameter string lo = str.tolower();
  parameter string sub = str.substr(1, 3);
  parameter int cmp1 = str.compare("World");
  parameter int cmp2 = str.compare("Hello");
  parameter int icmp = str.icompare("hELLO");
  parameter int l = str.len();
  parameter string num = "4_294_967_297";
  parameter integer a = num.atoi();
  parameter string hx = "1_0000_0001";
  parameter integer h = hx.atohex();
  parameter string neg = "-12";
  parameter integer n = neg.atoi();
  function [7:0] f(input string s, input integer index);
    f = s[index];
  endfunction
  localparam [7:0] HIGH = f("abc", 32);
  localparam [7:0] LOW = f("abc", -32);
  localparam [7:0] MID = f("abc", 1);
  initial begin
    $display("%0d %0d %s %s %s", c1, c5, up, lo, sub);
    $display("%0d %0d %0d %0d", cmp1 < 0, cmp2, icmp, l);
    $display("%0d %0d %0d", a, h, n);
    $display("%0d %0d %0d", HIGH, LOW, MID);
  end
endmodule
