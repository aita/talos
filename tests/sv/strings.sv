module t;
  string s, u;
  int n;
  initial begin
    s = "Hello";
    u = {s, ", world"};
    $display("%s %0d", u, u.len());
    $display("%s", u.toupper());
    $display("%s", $sformatf("v=%0d h=%h", 42, 8'hab));
    n = 7;
    s = $sformatf("%0d-%0d", n, n * 2);
    $display("[%s] %0d", s, s.len());
    if (s == "7-14") $display("eq");
    $display("%s", s.substr(2, 3));
    $finish;
  end
endmodule
