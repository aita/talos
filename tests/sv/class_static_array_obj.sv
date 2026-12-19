// a static unpacked array property accessed through an object handle
class C;
  static int tab[4];
  int k;
endclass
module top;
  C c;
  initial begin
    c = new;
    c.tab[1] = 5;
    C::tab[2] = 7;
    $display("%0d %0d %0d", c.tab[1], c.tab[2], C::tab[1] + c.tab[2]);
    foreach (c.tab[i]) $display("tab[%0d]=%0d", i, c.tab[i]);
  end
endmodule
