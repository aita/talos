// The result of map as an argument, an operand and a queue of class objects
// (IEEE 1800-2023 7.12.5)
module t; int q[$] = '{1,2,3}; int w[$];
 function int tot(int a[$]); return a.sum(); endfunction
 class T; int k; function new(int k); this.k=k; endfunction endclass
 T o[$];
 initial begin $display("%0d", tot(q.map with (item*2))); foreach(q[i]) w = {w, q.map with (item+i)}; $display("%p",w);
 o = q.map(x) with (mk(x)); $display("%0d %0d", o[2].k, o.size());
 w = o.map(e, i) with (e.k * 10 + e.i); $display("%p", w); 
 $display("%0d", q.map(x) with (q.sum() with (item*x)) == q); end
 function T mk(int i); mk = new(i); endfunction
endmodule
