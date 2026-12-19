// Functional coverage: crosses with binsof/intersect, cross ignore_bins,
// `with function sample`, transition bins (sequences, sets, [*n], [->n]),
// wildcard bins, `with` filters and illegal bins.
module top;
  // ---- cross: cx {lo, hi} x cy {auto[0..3]} = 8 tuples
  // lo_small takes (lo,0) (lo,1); hi3 ignores (hi,3); 5 automatic cross
  // bins remain: 6 bins in total.
  covergroup cg with function sample(bit [2:0] px, bit [1:0] py);
    cx: coverpoint px {
      bins lo = {[0:3]};
      bins hi = {[4:7]};
    }
    cy: coverpoint py;
    xy: cross cx, cy {
      bins lo_small = binsof(cx.lo) && binsof(cy) intersect {[0:1]};
      ignore_bins hi3 = binsof(cx) intersect {[4:7]} && binsof(cy) intersect {3};
    }
  endgroup

  // ---- transitions: values sampled at each posedge are, in order,
  //   1 2 3 4 5 6 8 9 9 9 10 0 10 11 13 15
  // hit: t12, t_multi, t_set[6=>8], rep3 (9,9,9), goto2 (10 .. 10 => 11),
  //      odd_hi (9 9 9 11 13; 15 is illegal); not hit: t_set[7=>8]
  //   -> w: 6/7 = 85.71
  // big[] = {12,13,14,15}: 13 and 15 hit -> 50.00; instance 67.86
  logic clk = 0;
  bit [3:0] w;
  covergroup cg2 @(posedge clk);
    coverpoint w {
      bins t12 = (1 => 2);
      bins t_multi = (3 => 4 => 5);
      bins t_set[] = (6, 7 => 8);
      bins rep3 = (9 [*3]);
      bins goto2 = (10 [-> 2] => 11);
      wildcard bins odd_hi = {4'b1??1};
      illegal_bins bad = {15};
    }
    cw: coverpoint w {
      bins big[] = {[0:15]} with (item > 11);
    }
  endgroup

  cg c = new;
  cg2 c2 = new;
  int seq[16] = '{1, 2, 3, 4, 5, 6, 8, 9, 9, 9, 10, 0, 10, 11, 13, 15};

  initial begin
    c.sample(1, 0);   // (lo,0): lo_small
    c.sample(5, 3);   // (hi,3): ignored
    c.sample(6, 1);   // (hi,1)
    c.sample(2, 3);   // (lo,3)
    // cx 100, cy 3/4, xy 3/6 -> (100 + 75 + 50) / 3 = 75.00
    $display("cg %0.2f %0.2f %0.2f %0.2f", c.cx.get_coverage(), c.cy.get_coverage(), c.xy.get_coverage(), c.get_coverage());
    foreach (seq[i]) begin
      w = seq[i];
      #5 clk = 1;
      #5 clk = 0;
    end
    $display("cg2 %0.2f %0.2f %0.2f", c2.w.get_coverage(), c2.cw.get_coverage(), c2.get_inst_coverage());
  end
endmodule
