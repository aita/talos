// sort / rsort of arrays whose elements are containers: ordered by the
// with clause (7.12.2; containers have no relational operators)
module t;
  int qq[$][$];
  int dd[][];
  typedef struct { int id; int q[$]; } s_t;
  s_t qs[$];
  initial begin
    qq = '{'{3,1}, '{1}, '{2,2,2}};
    qq.sort() with (item.size());
    $display("%p", qq);
    qq.rsort() with (item.size());
    $display("%p", qq);
    qq.sort() with (item[0]);
    $display("%p", qq);
    $display("%p", qq.min() with (item.size()));
    $display("%0d", qq.sum() with (item.size()));
    dd = new[3];
    dd[0] = '{5, 6}; dd[1] = '{4}; dd[2] = '{};
    dd.rsort() with (item.sum() with (int'(item)));
    $display("%p", dd);
    qs = '{'{id: 2, q: '{1}}, '{id: 1, q: '{1, 2}}};
    qs.sort() with (item.q.size());
    qs[0].q.push_back(9);
    $display("%p", qs);
    qs.rsort() with (item.id);
    $display("%p", qs);
  end
endmodule
