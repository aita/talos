// `static` variables inside automatic functions, methods and blocks keep
// their value between calls and are initialized once; unpacked array
// locals with initializers in methods
class C;
  static function int cnt();
    static int n;
    int m;
    n++;
    m++;
    return n * 10 + m;
  endfunction
  function int cnt2();
    static int k = 5;
    k++;
    return k;
  endfunction
  task show();
    bit [7:0] vals[3] = '{0, 255, 128};
    foreach (vals[i]) $display("vals[%0d]=%0d", i, vals[i]);
  endtask
endclass
module top;
  function automatic int f();
    static int s;
    int a;
    begin
      static int t = 100;
      t++;
      a = t;
    end
    s++;
    return s * 1000 + a;
  endfunction
  initial begin
    C c = new;
    $display("%0d %0d %0d", C::cnt(), C::cnt(), C::cnt());
    $display("%0d %0d", c.cnt2(), c.cnt2());
    $display("%0d %0d", f(), f());
    c.show();
  end
endmodule
