// covergroup extends (IEEE 1800-2023 19.4.1); bin arrays of real
// coverpoints and type_option.real_interval (19.5)
module t;
  class A;
    int x; bit [1:0] y;
    covergroup cg(int top);
      option.per_instance = 1;
      cx: coverpoint x { bins lo = {[0:top]}; bins hi = {[top+1:9]}; }
      cy: coverpoint y;
      xy: cross cx, cy;
    endgroup
    function new(); cg = new(4); endfunction
    function void hit(int x, bit [1:0] y); this.x = x; this.y = y; cg.sample(); endfunction
  endclass
  class B extends A;
    int z;
    covergroup extends cg;
      cy: coverpoint y { bins only3 = {3}; }
      cz: coverpoint z { bins neg = {[$:-1]}; bins pos = {[1:$]}; }
    endgroup
    function new(); super.new(); endfunction
  endclass
  class C extends B;
    covergroup extends cg;
      cx: coverpoint x { bins one = {1}; }
    endgroup
  endclass
  real r;
  real vals[4] = '{1.0, 1.5, 2.7, 0.2};
  covergroup cr;
    type_option.real_interval = 0.5;
    a: coverpoint r { bins b[] = {[1.0:2.7], 5.0}; }
    n: coverpoint r { bins b[4] = {[0.0:2.0]}; }
    w: coverpoint r { type_option.real_interval = 0.1; bins b[] = {[0.0:0.3]}; ignore_bins i = {[0.0:0.05]}; }
  endgroup
  cr c = new;
  initial begin
    static A a = new;
    static B b = new;
    static C k = new;
    a.hit(1, 0); a.hit(7, 1);
    $display("A %0.2f %0.2f %0.2f", a.cg.get_inst_coverage(), a.cg.cx.get_inst_coverage(), a.cg.cy.get_inst_coverage());
    b.z = 5;
    b.hit(1, 3);
    $display("B %0.2f %0.2f %0.2f %0.2f %0.2f", b.cg.get_inst_coverage(), b.cg.cx.get_inst_coverage(), b.cg.cy.get_inst_coverage(), b.cg.cz.get_inst_coverage(), b.cg.xy.get_inst_coverage());
    k.hit(1, 3);
    $display("C %0.2f %0.2f %0.2f", k.cg.get_inst_coverage(), k.cg.cx.get_inst_coverage(), k.cg.xy.get_inst_coverage());
    foreach (vals[i]) begin r = vals[i]; c.sample(); end
    $display("%0.2f %0.2f %0.2f", c.a.get_coverage(), c.n.get_coverage(), c.w.get_coverage());
  end
endmodule
