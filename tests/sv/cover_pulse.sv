// a sampling event whose expression changes and changes back within one
// time step still occurs (like `@(posedge ...)` of a waiting process)
module t;
  bit clks[2];
  int v;
  covergroup g @(posedge clks[1]);
    coverpoint v { bins b[] = {[0:3]}; }
  endgroup
  class C;
    bit ck;
    bit en = 1;
    int v;
    covergroup cg @(posedge ck);
      coverpoint v { bins b[] = {[0:3]}; }
    endgroup
    covergroup cg2(input int id) @(negedge this.ck iff (en && id > 0));
      coverpoint v { bins b[] = {[0:3]}; }
    endgroup
    function new(int id); cg = new; cg2 = new(id); endfunction
  endclass
  g gi = new;
  C o, p;
  int n;
  always @(posedge clks[1]) n++;
  initial begin
    o = new(1);
    p = new(0);
    for (int i = 0; i < 4; i++) begin
      #1;
      v = i; o.v = i; p.v = i;
      // a pulse: 0 -> 1 -> 0 in the same time step
      clks[1] = 1; o.ck = 1; p.ck = 1;
      clks[1] = 0; o.ck = 0; p.ck = 0;
      #0;
    end
    // a glitch in the other direction: 0 -> 1 at t, then 1 -> 0 -> 1 later
    #1 o.v = 0; o.ck = 1;
    #1 o.v = 1; o.ck = 0; o.ck = 1; #0;
    #1 $display("n %0d g %0.2f cg %0.2f cg2 %0.2f p.cg %0.2f p.cg2 %0.2f", n, gi.get_inst_coverage(),
                o.cg.get_inst_coverage(), o.cg2.get_inst_coverage(), p.cg.get_inst_coverage(), p.cg2.get_inst_coverage());
  end
endmodule
