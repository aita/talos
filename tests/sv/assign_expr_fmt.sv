// assignments as expressions (in parentheses); zero-padded %0Nd / %0N.Mf,
// %Nc
module t;
  int i, j, k;
  real r;
  string s;
  initial begin
    i = 1; j = i++ + ++i; $display("i=%0d j=%0d", i, j);
    k = (i += 2); $display("k=%0d i=%0d", k, i);
    k = (j = 7) + 1; $display("k=%0d j=%0d", k, j);
    if ((i <<= 1) > 8) $display("i=%0d", i);
    r = 0.5; $display("%0.2f", (r *= 3));
    while ((j -= 2) > 0) $write("%0d ", j);
    $display("");
    $display("%05d|%-5d|%5d|%3c|%-3c|", 42, 42, -42, "A", "B");
    $display("%05d|%08.3f|%06.1f", -42, 3.14159, -2.5);
    s = $sformatf("%04d-%02d", 7, 3); $display("%s", s);
  end
endmodule
