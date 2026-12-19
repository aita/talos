// reduction methods with a with clause (item, a named iterator, index())
// and without parentheses on fixed-size arrays held in class properties,
// compared with the same methods on a module array and a queue
module top;
  class C; bit [3:0] arr [4]; bit [3:0] q[$]; endclass
  bit [3:0] m [4];
  initial begin
    C x = new;
    x.arr[0] = 15; x.arr[1] = 15; x.arr[3] = 2;
    m[0] = 15; m[1] = 15; m[3] = 2;
    x.q = {15, 15, 0, 2};
    $display("%0d %0d %0d", m.sum() with (int'(item)), x.q.sum() with (int'(item)), x.arr.sum() with (int'(item)));
    $display("%0d %0d %0d", m.sum(e) with (e * e.index), x.q.sum(e) with (e * e.index), x.arr.sum(e) with (e * e.index));
    $display("%0d %0d %0d", m.sum() with (item > 3), x.q.sum() with (item > 3), x.arr.sum() with (item > 3));
    $display("%0d %0d %0d", m.product() with (item + 1), x.q.product() with (item + 1), x.arr.product() with (item + 1));
    $display("%0d %0d %0d", m.sum, x.q.sum, x.arr.sum);
  end
endmodule
