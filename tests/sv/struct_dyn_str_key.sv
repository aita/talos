// associative array keys holding strings (struct members, elements of
// containers) keep the string contents across garbage collections
module top;
  typedef struct { string s; int q[$]; } k_t;
  int m[k_t];
  string sq[$][2];
  initial begin
    k_t k;
    string g;
    for (int i = 0; i < 3; i++) begin
      k.s = $sformatf("key%0d", i);
      k.q = '{i};
      m[k] = i * 10;
      sq.push_back('{$sformatf("a%0d", i), $sformatf("b%0d", i)});
    end
    k.s = "";
    for (int i = 0; i < 300000; i++) begin
      g = $sformatf("garbage%0d", i);
      #1;
    end
    foreach (m[x]) $display("%s %p %0d", x.s, x.q, m[x]);
    k.s = $sformatf("key%0d", 1); k.q = '{1};
    $display("%0d %0d %p", m.exists(k), m[k], sq);
  end
endmodule
