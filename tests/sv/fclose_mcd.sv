// $fclose of a multichannel descriptor closes every channel whose bit is set
// (IEEE 1800-2017 21.3.1); output to a closed channel is ignored
module t;
  integer a, b, c, both, fd, n;
  string s;
  initial begin
    a = $fopen("tests/sv/fclose_mcd_a.dat");
    b = $fopen("tests/sv/fclose_mcd_b.dat");
    c = $fopen("tests/sv/fclose_mcd_c.dat");
    both = a | b;
    $fdisplay(both, "first");
    $fclose(both);
    $fdisplay(a, "after-a");
    $fdisplay(b, "after-b");
    $fdisplay(both, "after-both");
    $fdisplay(c, "c-open");
    $fclose(c);
    fd = $fopen("tests/sv/fclose_mcd_a.dat", "r");
    n = $fgets(s, fd); $write("a: %s", s);
    n = $fgets(s, fd); $display("a eof: %0d", n);
    $fclose(fd);
    fd = $fopen("tests/sv/fclose_mcd_b.dat", "r");
    n = $fgets(s, fd); $write("b: %s", s);
    n = $fgets(s, fd); $display("b eof: %0d", n);
    $fclose(fd);
    fd = $fopen("tests/sv/fclose_mcd_c.dat", "r");
    n = $fgets(s, fd); $write("c: %s", s);
    $fclose(fd);
  end
endmodule
