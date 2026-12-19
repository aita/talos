// covergroups embedded in classes: one instance per object created in the
// constructor, sample(), arguments, a module clock and an event property
// of the object as sampling events, coverage per instance and per type
module t;
  bit clk;
  class Pkt;
    rand bit [3:0] addr;
    rand bit kind;
    event smp;
    covergroup cg;
      option.per_instance = 1;
      ca: coverpoint addr { bins lo = {[0:7]}; bins hi = {[8:15]}; }
      ck: coverpoint kind;
      x: cross ca, ck;
    endgroup
    covergroup cg_ev @(smp);
      coverpoint addr { bins b[4] = {[0:15]}; }
    endgroup
    covergroup cg_clk @(posedge clk);
      coverpoint kind;
    endgroup
    covergroup cg_arg (int lim) with function sample(bit [3:0] v);
      coverpoint v { bins small = {[0:lim]}; bins big = {[lim+1:15]}; }
    endgroup
    function new(int lim);
      cg = new;
      cg_ev = new;
      cg_clk = new;
      cg_arg = new(lim);
    endfunction
    function void do_sample();
      cg.sample();
      cg_arg.sample(addr);
    endfunction
  endclass
  Pkt p1, p2;
  always #5 clk = ~clk;
  initial begin
    p1 = new(3);
    p2 = new(10);
    p1.addr = 1; p1.kind = 0; p1.do_sample();
    p1.addr = 9; p1.kind = 1; p1.do_sample();
    p2.addr = 2; p2.kind = 1; p2.do_sample();
    $display("p1 cg %0.2f p2 cg %0.2f", p1.cg.get_inst_coverage(), p2.cg.get_inst_coverage());
    $display("p1 ca %0.2f", p1.cg.ca.get_inst_coverage());
    $display("p1 arg %0.2f p2 arg %0.2f", p1.cg_arg.get_inst_coverage(), p2.cg_arg.get_inst_coverage());
    ->p1.smp;
    p1.addr = 15; ->p1.smp;
    $display("ev p1 %0.2f p2 %0.2f", p1.cg_ev.get_inst_coverage(), p2.cg_ev.get_inst_coverage());
    p1.kind = 0; p2.kind = 1;
    @(posedge clk); #1;
    $display("clk p1 %0.2f p2 %0.2f", p1.cg_clk.get_inst_coverage(), p2.cg_clk.get_inst_coverage());
    $display("type cg %0.2f", p1.cg.get_coverage());
    $finish;
  end
endmodule
