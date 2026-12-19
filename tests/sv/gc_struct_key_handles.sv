// class handles and strings held by struct keys of associative arrays
// (narrow, wide and holding a queue) keep their objects alive across
// garbage collections
module top;
  class C; int v; function new(int v); this.v = v; endfunction endclass
  typedef struct { C c; string s; int q[$]; } k_t;
  typedef struct { C c; string s; } p_t;
  int m[k_t];
  int pm[p_t];
  typedef struct { C c; } n_t;
  int nm[n_t];
  initial begin
    k_t k;
    p_t p;
    n_t n;
    C g;
    string gs;
    for (int i = 0; i < 3; i++) begin
      k.c = new(i); k.s = $sformatf("k%0d", i); k.q = '{i};
      m[k] = i;
      p.c = new(i + 10); p.s = $sformatf("p%0d", i);
      pm[p] = i;
      n.c = new(i + 20); nm[n] = i;
    end
    k.c = null; p.c = null; n.c = null;
    for (int i = 0; i < 300000; i++) begin
      g = new(i);
      gs = $sformatf("g%0d", i);
      #1;
    end
    foreach (m[x]) $display("%0d %s %p %0d", x.c.v, x.s, x.q, m[x]);
    foreach (pm[x]) $display("%0d %s %0d", x.c.v, x.s, pm[x]);
    foreach (nm[x]) $display("%0d %0d", x.c.v, nm[x]);
  end
endmodule
