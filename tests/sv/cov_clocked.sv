// Functional coverage: clocked sampling, constructor arguments (ref, input,
// default), coverpoint iff, enum automatic bins, multiple instances,
// option.at_least / weight / auto_bin_max / per_instance.
//
// posedge clk at 5, 15, 25, 35, 45 samples (st, data, en):
//   (IDLE,15,1) (RUN,15,1) (RUN,150,0) (RUN,150,1) (RUN,5,1)
// cg_st: auto[IDLE], auto[RUN] of 3 enum bins -> 66.67
// cg_data cp (iff en) samples 15, 15, 150, 5; cpa samples all five values.
//   d1 (lo 10, hi 20, at_least 2): in_range 2, below 1, above 1 -> 1/3;
//      cpa (4 auto bins of 64 values, weight 2): [0:63] 3, [128:191] 2 -> 2/4
//      instance = (33.33 + 2 * 50) / 3 = 44.44
//   d2 (lo 100, hi 200, at_least 1): below 3, in_range 1 -> 2/3; cpa 2/4
//      instance = (66.67 + 2 * 50) / 3 = 55.56
//   type coverage (merge_instances = 0): mean of the instances = 50.00
// $get_coverage = (66.67 + 50) / 2 = 58.33
module top;
  typedef enum {IDLE, RUN, STOP} st_t;
  logic clk = 0;
  st_t st = IDLE;
  bit [7:0] data;
  bit en;

  covergroup cg_st @(posedge clk);
    coverpoint st;
  endgroup

  covergroup cg_data(ref bit [7:0] v, input int lo, input int hi, input int al = 2) @(posedge clk);
    option.per_instance = 1;
    option.at_least = al;
    cp: coverpoint v iff (en) {
      bins in_range = {[lo:hi]};
      bins below = {[0:lo-1]};
      bins above = {[hi+1:255]};
    }
    cpa: coverpoint v {
      option.auto_bin_max = 4;
      option.weight = 2;
    }
  endgroup

  cg_st s = new;
  cg_data d1 = new(data, 10, 20);
  cg_data d2 = new(data, 100, 200, 1);

  always #5 clk = ~clk;

  initial begin
    en = 1; data = 15;
    #10 st = RUN;
    #10 data = 150; en = 0;
    #10 en = 1;
    #10 data = 5;
    #10;
    $display("st %0.2f %0.2f", s.get_coverage(), cg_st::get_coverage());
    $display("d1 %0.2f cp %0.2f cpa %0.2f", d1.get_inst_coverage(), d1.cp.get_inst_coverage(), d1.cpa.get_inst_coverage());
    $display("d2 %0.2f cp %0.2f cpa %0.2f", d2.get_inst_coverage(), d2.cp.get_inst_coverage(), d2.cpa.get_inst_coverage());
    $display("type %0.2f cp %0.2f", d1.get_coverage(), d2.cp.get_coverage());
    $display("all %0.2f", $get_coverage());
    $finish;
  end
endmodule
