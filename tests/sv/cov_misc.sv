// Functional coverage: covergroups in interfaces, arrays of handles,
// type_option.merge_instances, runtime option assignment, signed and
// 4-state coverpoints, a coverpoint with a data type, crosses with an
// implicit coverpoint, !binsof / illegal / ignore cross bins, [=n] and
// wildcard transitions, default sequence, `bins = cp with`, @@(begin task),
// a handle declared in a block, $coverage_control.
interface bus_if(input logic clk);
  logic [1:0] kind;
  covergroup icg @(posedge clk);
    coverpoint kind;
  endgroup
  icg ic = new;
endinterface

module top;
  logic clk = 0;
  bus_if bi(clk);
  bit [2:0] v;
  logic [1:0] lx;
  bit signed [2:0] sv;
  bit [3:0] p, z;

  // A: instance 0 bins b[0..3], instance 1 bins b[2..5]; samples 1, 2 / 5.
  //    instances 2/4 = 50 and 1/4 = 25; merged by name: b[0..5], 3 of 6 hit
  covergroup ga(input int base);
    type_option.merge_instances = 1;
    cp: coverpoint v { bins b[] = {[base:base+3]}; }
  endgroup
  ga gs[2];

  // B: samples (sv, lx, p, z): (-4,0x,3,0) (3,1,9,0) (-1,2,12,5) (-1,3,1,2) (-1,3,14,15)
  //    cs 3/8, cl 3/4 (x not counted), ct (p as 2 bits: 3 1 0 1 2) 4/4,
  //    cpz 2/2, z (implicit, 16 bins) 4/16, xz: 32 tuples, z0 = 2, bad = 1,
  //    ig = 12, 17 automatic bins; z0, <lo,2>, <hi,5> hit -> 3/18;
  //    (hi,15) is illegal.
  //    instance: (37.5 + 75 + 100 + 100 + 25 + 16.67) / 6 = 59.03
  //    cs.option.weight = 0: (75 + 100 + 100 + 25 + 16.67) / 5 = 63.33
  //    option.at_least = 2: cl 1/4, ct 1/4, cpz 2/2, z 1/16, xz 1/18 -> 32.36
  covergroup gb;
    cs: coverpoint sv;
    cl: coverpoint lx;
    bit [1:0] ct : coverpoint p;
    cpz: coverpoint p { bins lo = {[0:7]}; bins hi = {[8:15]}; }
    xz: cross cpz, z {
      bins z0 = binsof(z) intersect {0};
      illegal_bins bad = binsof(cpz.hi) && binsof(z) intersect {15};
      ignore_bins ig = !binsof(z) intersect {[0:3]} && binsof(cpz.lo);
    }
  endgroup
  gb gbi = new;

  // D: samples p = 2 5 2 6 7 1 9 3: nc (2 twice, then 7), wt (1 => 9) and
  //    b_all ({0..3}) hit, never not: 3/4
  covergroup gd;
    coverpoint p {
      bins nc = (2 [= 2] => 7);
      wildcard bins wt = (4'b000? => 4'b1???);
      bins never = (7 => 7);
      bins b_all = p with (item inside {[0:3]});
      bins ds = default sequence;
    }
  endgroup
  gd gdi = new;

  // E: sampled when tick_task starts
  covergroup ge @@(begin tick_task);
    coverpoint v { bins zero = {0}; bins nonzero = {[1:7]}; }
  endgroup

  task tick_task();
  endtask

  int seq[8] = '{2, 5, 2, 6, 7, 1, 9, 3};

  initial begin
    // A
    foreach (gs[i]) gs[i] = new(2 * i);
    v = 1; gs[0].sample();
    v = 2; gs[0].sample();
    v = 5; gs[1].sample();
    $display("A %0.2f %0.2f %0.2f", gs[0].get_inst_coverage(), gs[1].get_inst_coverage(), gs[1].get_coverage());
    // B
    sv = -4; lx = 2'b0x; p = 3; z = 0; gbi.sample();
    sv = 3; lx = 1; p = 9; z = 0; gbi.sample();
    sv = -1; lx = 2; p = 12; z = 5; gbi.sample();
    lx = 3; p = 1; z = 2; gbi.sample();
    p = 14; z = 15; gbi.sample();
    $display("B %0.2f %0.2f %0.2f %0.2f %0.2f", gbi.cs.get_coverage(), gbi.cl.get_coverage(), gbi.ct.get_coverage(), gbi.z.get_coverage(), gbi.xz.get_coverage());
    $display("B %0.2f", gbi.get_inst_coverage());
    gbi.cs.option.weight = 0;
    $display("B %0.2f", gbi.get_inst_coverage());
    gbi.option.at_least = 2;
    $display("B %0.2f", gbi.get_inst_coverage());
    // D
    foreach (seq[i]) begin
      p = seq[i];
      gdi.sample();
    end
    $display("D %0.2f", gdi.get_coverage());
    // E: a handle declared in a block
    begin
      ge g = new;
      v = 0; tick_task();
      $display("E %0.2f", g.get_inst_coverage());
      v = 3; tick_task();
      $display("E %0.2f", g.get_inst_coverage());
    end
    // interface covergroup: kinds 0 and 3 of 4
    bi.kind = 0; #1 clk = 1; #1 clk = 0;
    bi.kind = 3; #1 clk = 1; #1 clk = 0;
    $display("I %0.2f", bi.ic.get_coverage());
    // $coverage_control: stop, sample, start, reset
    void'($coverage_control(1, 0, 0, top));
    bi.kind = 1; #1 clk = 1; #1 clk = 0;
    $display("I %0.2f", bi.ic.get_coverage());
    $coverage_control(0, 0, 0, top);
    bi.kind = 1; #1 clk = 1; #1 clk = 0;
    $display("I %0.2f", bi.ic.get_coverage());
    $display("reset %0d", $coverage_control(2, 0, 0, top));
    $display("I %0.2f D %0.2f", bi.ic.get_coverage(), gdi.get_coverage());
  end
endmodule
