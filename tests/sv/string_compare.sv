// string methods compare / icompare (IEEE 1800-2017 6.16.8, 6.16.9: like
// strcmp, so only the sign is checked) and relational operators on strings
module top;
  string a, b;
  function automatic string sgn(int x);
    return x < 0 ? "<0" : x > 0 ? ">0" : "0";
  endfunction
  initial begin
    a = "abc"; b = "abd";
    $display("%s %s %s", sgn(a.compare(b)), sgn(b.compare(a)), sgn(a.compare("abc")));
    a = "Hello"; b = "hello";
    $display("%s %s", sgn(a.compare(b)), sgn(a.icompare(b)));
    $display("%s %s", sgn(a.icompare("HELLO!")), sgn(a.icompare("HELL")));
    $display("%0d %0d %0d %0d", a < b, a > b, a <= "Hello", a >= "Hellp");
    a = "";
    $display("%s %s", sgn(a.compare("")), sgn(a.compare("x")));
  end
endmodule
