// extern methods of nested classes defined outside the class
class Outer;
  int base = 100;
  class Inner;
    int v;
    static int cnt;
    extern function new(int v);
    extern function int f(int x);
    extern task t(output int r);
    extern static function int s();
    class Deep;
      int d;
      extern function int g();
    endclass
  endclass
  extern function int h();
  extern static function Inner mk(int v = 9);
endclass
function Outer::Inner Outer::mk(int v);
  Inner i = new(v);
  return i;
endfunction
function Outer::Inner::new(int v);
  this.v = v;
  cnt++;
endfunction
function int Outer::Inner::f(int x);
  return v * x;
endfunction
task Outer::Inner::t(output int r);
  #1 r = v + 1;
endtask
function int Outer::Inner::s();
  return cnt;
endfunction
function int Outer::Inner::Deep::g();
  return d + 7;
endfunction
function int Outer::h();
  Inner i = new(3);
  return base + i.f(2);
endfunction
module t;
  initial begin
    Outer o = new;
    Outer::Inner i = new(5);
    Outer::Inner::Deep dp = new;
    int r;
    dp.d = 4;
    $display("%0d %0d %0d", i.f(3), o.h(), dp.g());
    i.t(r);
    $display("%0d %0d %0t", r, Outer::Inner::s(), $time);
    i = Outer::mk();
    $display("%0d %0d", i.v, Outer::Inner::cnt);
  end
endmodule
