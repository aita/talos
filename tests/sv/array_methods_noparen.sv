// built-in array methods called without parentheses as statements, and
// unique() with a with clause grouping x and z keys separately
module top;
  int ia[] = '{4, 5, 3, 1};
  int fa[4] = '{7, 2, 9, 4};
  int q[$] = '{3, 1, 2};
  int map[string];
  int r[$];
  integer iq[$];
  integer ir[$];
  initial begin
    ia.sort;
    $display("%p", ia);
    ia.rsort;
    $display("%p", ia);
    fa.reverse;
    $display("%p", fa);
    fa.sort;
    $display("%p", fa);
    q.reverse;
    $display("%p", q);
    q.delete;
    $display("%0d", q.size);
    map["a"] = 1;
    map["b"] = 2;
    map.delete;
    $display("%0d", map.num);
    ia.delete;
    $display("%0d", ia.size);
    iq = '{4, 7, 2, 5, 1'bx, 1'bz, 1'bx};
    ir = iq.unique() with (item > 2);
    $display("%p", ir);
    ir = iq.unique() with (item);
    $display("%p", ir);
    r = iq.unique_index() with (item);
    $display("%p", r);
  end
endmodule
