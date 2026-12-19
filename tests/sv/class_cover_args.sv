// embedded covergroups whose sampling event uses the object (a property,
// `this.x`) together with other constructor arguments (input and ref)
module t;
  bit clk;
  int sel;
  class C;
    bit en;
    bit ck;
    int v;
    // ref argument in the event, property and input argument in iff
    covergroup cg(ref bit c, input int id) @(posedge c iff (en && id == sel));
      coverpoint v { bins b[] = {[0:7]}; }
    endgroup
    // property in the event, input argument in iff
    covergroup cg2(input int id) @(posedge this.ck iff (id == sel));
      coverpoint v { bins b[] = {[0:7]}; }
    endgroup
    // property and input argument in the event expression itself
    covergroup cg3(input int id) @(posedge (ck & id[0]));
      coverpoint v { bins b[] = {[0:7]}; }
    endgroup
    function new(int id);
      cg = new(clk, id);
      cg2 = new(id);
      cg3 = new(id);
    endfunction
  endclass
  C a, b;
  initial begin
    a = new(0); b = new(1);
    a.en = 1; b.en = 1;
    for (int i = 0; i < 8; i++) begin
      a.v = i; b.v = 7 - i;
      sel = i % 2;
      if (i == 5) b.en = 0;
      #1 clk = 1; a.ck = 1; b.ck = 1;
      #1 clk = 0; a.ck = 0; b.ck = 0;
    end
    // a: i = 0 2 4 6 -> 4 of 8 bins; b: i = 1 3 (5, 7 disabled) -> 2 bins
    $display("cg  a %0.2f b %0.2f", a.cg.get_inst_coverage(), b.cg.get_inst_coverage());
    // a: i = 0 2 4 6; b: i = 1 3 5 7
    $display("cg2 a %0.2f b %0.2f", a.cg2.get_inst_coverage(), b.cg2.get_inst_coverage());
    // a: never (id[0] = 0); b: every cycle
    $display("cg3 a %0.2f b %0.2f", a.cg3.get_inst_coverage(), b.cg3.get_inst_coverage());
  end
endmodule
