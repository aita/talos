// covergroups embedded in classes sampled on object-dependent events:
// @(posedge this.b), @(ev[i]) of an event array property, @(posedge s.clk)
// through a handle property, iff and `or` (hand-checked against IEEE 1800-2017
// 19.3 and 19.4; Verilator 5.020 does not support covergroups)
class Sub;
  bit clk;
  event e;
endclass
class C;
  bit b; int v; int id; event ev[2];
  Sub s;
  covergroup cg @(posedge this.b);
    coverpoint v { bins lo = {[0:4]}; bins hi = {[5:9]}; }
  endgroup
  covergroup cg2 @(ev[1]);
    coverpoint v { bins lo = {[0:4]}; bins hi = {[5:9]}; }
  endgroup
  covergroup cg3 @(posedge s.clk);
    coverpoint v { bins lo = {[0:4]}; bins hi = {[5:9]}; }
  endgroup
  covergroup cg4 @(posedge this.b iff (v > 5) or s.e);
    coverpoint v { bins lo = {[0:4]}; bins hi = {[5:9]}; }
  endgroup
  function new(int id);
    this.id = id;
    s = new;
    cg = new; cg2 = new; cg3 = new; cg4 = new;
  endfunction
endclass
module t;
  C a, b;
  initial begin
    a = new(1); b = new(2);
    #1 a.v = 3; a.b = 1;
    #1 b.v = 7; b.b = 1;
    #1 a.b = 0; b.b = 0;
    #1 a.v = 8; a.b = 1;
    #1 $display("cg %0.1f %0.1f", a.cg.get_inst_coverage(), b.cg.get_inst_coverage());
    -> a.ev[1];
    #1 a.v = 2; -> b.ev[0];
    #1 $display("cg2 %0.1f %0.1f", a.cg2.get_inst_coverage(), b.cg2.get_inst_coverage());
    b.s.clk = 1;
    #1 $display("cg3 %0.1f %0.1f", a.cg3.get_inst_coverage(), b.cg3.get_inst_coverage());
    $display("cg4 %0.1f %0.1f", a.cg4.get_inst_coverage(), b.cg4.get_inst_coverage());
    -> a.s.e;
    #1 $display("cg4 %0.1f %0.1f", a.cg4.get_inst_coverage(), b.cg4.get_inst_coverage());
  end
endmodule
