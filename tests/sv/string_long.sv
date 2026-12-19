// Strings of any length (IEEE 1800-2017 6.16): longer than 2048 characters
// and 100000 characters, built by concatenation, replication, $sformatf,
// methods; read back with len, getc, substr, compare and %s.
module top;
  function automatic int csum(string s);
    int c = 0;
    for (int i = 0; i < s.len(); i++) c = (c * 31 + s[i]) & 32'h7fffffff;
    return c;
  endfunction

  function automatic string rep(string s, int n);
    string r = "";
    for (int i = 0; i < n; i++) r = {r, s};
    return r;
  endfunction

  string a, b, c, big;
  int n;
  initial begin
    // 3000 characters by repeated concatenation
    a = "";
    for (int i = 0; i < 300; i++) a = {a, $sformatf("<%04d-abc>", i)};
    $display("a.len=%0d first=%s last=%s sum=%0d", a.len(), a.substr(0, 9), a.substr(a.len() - 10, a.len() - 1), csum(a));
    $display("a[2999]=%s a[1500]=%s", string'(a[2999]), string'(a[1500]));
    // replication with a non-constant count
    n = 3000;
    b = {n{"xy"}};
    $display("b.len=%0d %s", b.len(), b.substr(5995, 5999));
    // 100000 characters
    big = rep("0123456789", 10000);
    $display("big.len=%0d sum=%0d", big.len(), csum(big));
    $display("big tail=%s", big.substr(99990, 99999));
    // comparisons see the whole string
    c = big;
    c.putc(99999, "X");
    $display("eq=%0d ne=%0d lt=%0d gt=%0d cmp=%0d", big == c, big != c, big < c, big > c, big.compare(c) < 0);
    c = {big, "!"};
    $display("prefix lt=%0d len=%0d", big < c, c.len());
    // methods on long strings
    c = big.toupper();
    $display("upper same=%0d", c == big);
    c = {rep("ab", 2000), "Z"};
    c = c.toupper();
    $display("upper %s %0d", c.substr(3995, 4000), c.len());
    c = c.tolower();
    $display("lower %s", c.substr(3995, 4000));
    // $sformatf with a long string argument and a long result
    c = $sformatf("[%s]", a);
    $display("fmt len=%0d %s", c.len(), c.substr(c.len() - 5, c.len() - 1));
    c = $sformatf("%0d:%s:%0d", 7, big, 9);
    $display("fmt2 len=%0d %s", c.len(), c.substr(c.len() - 4, c.len() - 1));
    // %s of a long string
    $display("%s", b.substr(0, 9));
    $sformat(c, "%s%s", a, a);
    $display("sformat len=%0d", c.len());
    // atoi of a long digit string (accumulated modulo 2**64, low bits kept)
    c = {rep("0", 5000), "12345"};
    $display("atoi=%0d", c.atoi());
    // a long string converted to a vector keeps the last characters
    begin
      logic [63:0] v;
      v = 64'(big);
      $display("vec=%s", v);
    end
    $finish;
  end
endmodule
