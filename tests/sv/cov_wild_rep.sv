// talos-flags: --coverage
// Functional coverage: arrays of wildcard bins (one bin per matching
// value), transition bins with consecutive [*n], goto [->n] and
// non-consecutive [=n] repetition, stop() / start() of a coverpoint and an
// option changed at run time. Hand-derived values:
//  pw: w[] = {4'b1?0?} -> w[8] w[9] w[12] w[13]; samples hit 8, 12, 13
//      (9 is sampled only while pw is stopped): 3/4 = 75.00
//  pt: t = (1 => 2 [*2] => 3): samples 1 2 2 3 -> hit once
//      g = (5 [-> 2] => 6): 5 7 5 6 -> hit once
//      n = (4 [= 2] => 15): 4 4 0 15 -> 4 twice, then 0, then 15: hit once
//      u = (14 => 14), v = (9 => 9): never
//      3/5 = 60.00
//  group: (75 + 60) / 2 = 67.50; after pt.option.weight = 0: 75.00
module top;
  bit [3:0] a;
  covergroup g;
    pw: coverpoint a { wildcard bins w[] = {4'b1?0?}; }
    pt: coverpoint a {
      bins t = (1 => 2 [*2] => 3);
      bins g = (5 [-> 2] => 6);
      bins n = (4 [= 2] => 15);
      bins u = (14 => 14);
      bins v = (9 => 9);
    }
  endgroup
  g c = new;
  task s(bit [3:0] v);
    a = v;
    c.sample();
  endtask
  initial begin
    s(8); s(1); s(2); s(2); s(3); s(12);
    c.pw.stop();
    s(9);
    c.pw.start();
    s(13); s(5); s(7); s(5); s(6); s(4); s(4); s(0); s(15);
    $display("pw %0.2f pt %0.2f group %0.2f", c.pw.get_coverage(), c.pt.get_coverage(), c.get_coverage());
    c.pt.option.weight = 0;
    $display("pw %0.2f pt %0.2f group %0.2f", c.pw.get_coverage(), c.pt.get_coverage(), c.get_coverage());
  end
endmodule
