// array ordering methods (IEEE 1800-2017 7.12.2) on fixed-size arrays in
// class properties, and random stability of shuffle() (18.14): the same
// random state gives the same permutation
module top;
  class C;
    int tab1[5] = '{1, 2, 3, 4, 5};
    int tab2[5] = '{1, 2, 3, 4, 5};
    byte r[2:0] = '{1, 2, 3};
    int d[] = '{1, 2, 3};
    task run();
      process p = process::self();
      string st = p.get_randstate();
      tab1.shuffle;
      p.set_randstate(st);
      tab2.shuffle();
      $display("same permutation: %0d, sum %0d", tab1 == tab2, tab1.sum());
      tab1.reverse();
      tab2.reverse;
      $display("reversed: %0d", tab1 == tab2);
      tab1.sort;
      tab2.rsort();
      $display("%p %p", tab1, tab2);
      r.reverse();
      $display("%p", r);
      p.set_randstate(st);
      d.shuffle;
      $display("%0d", d.sum());
    endtask
  endclass
  initial begin
    C c = new;
    c.run();
  end
endmodule
