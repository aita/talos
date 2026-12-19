// talos-flags: --coverage
// Functional coverage: bins from array expressions (`bins b[] = fa`,
// `bins b = q`), `bins b[] = default`, cross bin selections with
// `with (...) [matches n|$]`, arrays of cross bins (`bins b[] = ...`),
// functions in a cross body returning CrossQueueType (cross set expressions
// with `matches`).
//
// Hand-derived values:
//  g1.pa: fixed[] = fa = {1, 3, 5} (one bin each), qq = q = {6, 7},
//         others[] = default. Samples 0 1 4 4 6 2: fixed[1] and qq hit,
//         2/4 = 50.00; others[0] = 1, others[2] = 1, others[4] = 2
//  g2: ca bins v[0..3], cb bins lo = {0,1}, hi = {2,3}
//   x: sum_small = with (ca + cb < 2)            -> <v0,lo> <v1,lo>
//      all_lt = (ca && cb.hi) with (ca < cb) matches $ -> <v0,hi> <v1,hi>
//      any_lt[] = cb.hi with (ca < cb)            -> 3 bins (v0, v1, v2)
//      ig: ca == 3 ignored; remaining automatic bin <v2,lo>: 6 bins
//      samples (0,0) (1,3): sum_small, all_lt, any_lt[<v[1],hi>] = 3/6 = 50.00
//   y: diag = pick(2) = {(0,0), (1,1)}           -> <v0,lo> <v1,lo>
//      d2 = grid(3) matches 2: value tuples (i,j) with i + j <= 3;
//           cross products with at least two of them:
//           <v0,lo> <v1,lo> <v0,hi> <v2,lo>
//      automatic bins: the 4 others; 6 bins; samples hit diag, d2 and
//      <v1,hi>: 3/6 = 50.00
module top;
  bit [2:0] a, b;
  int fa[3] = '{1, 3, 5};
  int q[$];
  covergroup g1;
    pa: coverpoint a { bins fixed[] = fa; bins qq = q; bins others[] = default; }
  endgroup
  covergroup g2;
    ca: coverpoint a { bins v[] = {[0:3]}; }
    cb: coverpoint b { bins lo = {[0:1]}; bins hi = {[2:3]}; }
    x: cross ca, cb {
      bins sum_small = binsof(ca) with (ca + cb < 2);
      bins all_lt = (binsof(ca) && binsof(cb.hi)) with (ca < cb) matches $;
      bins any_lt[] = binsof(cb.hi) with (ca < cb);
      ignore_bins ig = binsof(ca) intersect {3};
    }
    y: cross ca, cb {
      function CrossQueueType pick(int n);
        for (int i = 0; i < n; i++) pick.push_back('{i, i});
      endfunction
      function CrossQueueType grid(int k);
        for (int i = 0; i < 4; i++)
          for (int j = 0; j < 4; j++)
            if (i + j <= k) grid.push_back('{i, j});
      endfunction
      bins diag = pick(2);
      bins d2 = grid(3) matches 2;
    }
  endgroup
  g1 c1;
  g2 c2 = new;
  initial begin
    q = {6, 7};
    c1 = new;
    a = 0; c1.sample(); a = 1; c1.sample(); a = 4; c1.sample();
    a = 4; c1.sample(); a = 6; c1.sample(); a = 2; c1.sample();
    $display("g1 %0.2f", c1.get_inst_coverage());
    a = 0; b = 0; c2.sample();
    a = 1; b = 3; c2.sample();
    $display("x %0.2f y %0.2f", c2.x.get_inst_coverage(), c2.y.get_inst_coverage());
  end
endmodule
