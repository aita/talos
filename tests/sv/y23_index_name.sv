// The index method in with clauses over class objects and in constraints, and
// its name as the second iterator argument (IEEE 1800-2023 7.12.4)
module t;
 class E; int v; int index = 70; function new(int v); this.v=v; endfunction endclass
 class F; int v; function new(int v); this.v=v; endfunction endclass
 class R; rand bit [7:0] a[4]; constraint c { a.sum(x, k) with (int'(x) * x.k) == 30; a.sum() with (int'(item)) == 40; } endclass
 E e[$]; F f[$]; int w[$]; R r = new; int tot;
 initial begin for (int i=0;i<3;i++) begin e.push_back(mke(i*2)); f.push_back(mkf(i*2)); end
 w = e.map(x) with (x.index); $display("%p", w);
 w = e.map(x,index) with (x.index + x.v); $display("%p", w);
 w = e.map(x,k) with (x.k + x.index); $display("%p", w);
 w = f.map(x) with (x.index + x.v); $display("%p", w);
 w = f.map(x) with (x.index() + x.v); $display("%p", w);
 void'(r.randomize()); foreach (r.a[i]) tot += r.a[i]*i; $display("%0d %0d", tot, r.a.sum() with (int'(item))); end
 function E mke(int i); mke = new(i); endfunction
 function F mkf(int i); mkf = new(i); endfunction
endmodule
