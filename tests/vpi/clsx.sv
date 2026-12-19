// Design for the VPI test clsx_vpi.c: class properties with their declared
// types, array properties and their elements, methods and constraints
// (IEEE 1800-2017 37.29, 37.31).
typedef enum logic [1:0] {RED, GREEN, BLUE} color_t;
typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
class Item;
  int i = -5;
  byte b = 8'sh7f;
  shortint si = 300;
  longint li = 64'd123456789012;
  bit bt = 1;
  bit [3:0] nib = 4'ha;
  logic lg = 0;
  integer ig = 17;
  time tm = 99;
  color_t col = BLUE;
  pair_t pr = 8'h5a;
  real r = 2.5;
  string s = "str";
  int fa[3] = '{10, 20, 30};
  byte fb[2:0] = '{1, 2, 3};
  int da[] = '{7, 8};
  int q[$] = '{4, 5, 6};
  int aa[int];
  string sq[$] = '{"x", "yz"};
  Item kids[$];
  rand int ri;
  randc bit [1:0] rc;
  constraint c_lo { ri > 0; ri < 100; }
  function int sum();
    return i + fa[0];
  endfunction
  virtual task tick(input int n);
    #n;
  endtask
  static function int twice(int x);
    return 2 * x;
  endfunction
endclass
class Derived extends Item;
  constraint c_hi { ri > 50; }
  virtual task tick(input int n);
    #(n + 1);
  endtask
endclass
module top;
  Item it;
  Derived dv;
  initial begin
    it = new;
    dv = new;
    it.aa[3] = 33;
    it.aa[-1] = 11;
    it.kids.push_back(dv);
    dv.c_lo.constraint_mode(0);
    dv.ri.rand_mode(0);
    $display("sv: sum %0d twice %0d", it.sum(), Item::twice(4));
    it.tick(1);
    dv.tick(1);
    #1 $clsx_show;
    $display("sv: fa %p fb %p da %p q %p aa %p sq %p", it.fa, it.fb, it.da, it.q, it.aa, it.sq);
    $finish;
  end
endmodule
