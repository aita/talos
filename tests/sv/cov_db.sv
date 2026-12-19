// Functional coverage database and coverage counts; expected values derived
// by hand (IEEE 1800-2017 §19.8, §19.9, §40.3):
// - cp has 4 automatic bins (2-bit), cb 2, the cross cp x cb 8; after the
//   samples (a,b) = (0,0), (1,0): cp 2/4, cb 1/2, x 2/8 -> 41.67%
// - get_coverage(covered, total) on the covergroup: sums over the items:
//   5 of 14; on a coverpoint: that item's bins
// - $coverage_get / $coverage_get_max: covered / total bins of all
//   covergroups (5, 14); statement coverage (22) with scope_def 0 (neither
//   SV_COV_MODULE nor SV_COV_HIER): bad arguments, SV_COV_ERROR (-1)
// - $coverage_save writes the database (format in cover_db.rs);
//   $coverage_control(2) resets the bins; $coverage_merge adds the saved
//   hits back (coverage restored, hits counted once); merging again doubles
//   the hits (coverage unchanged); a missing file gives SV_COV_NOCOV (0)
module top;
  bit [1:0] a; bit b;
  covergroup cg;
    cp: coverpoint a;
    cb: coverpoint b;
    x: cross cp, cb;
  endgroup
  cg c = new;
  int covd, tot, r, fd; string line;
  initial begin
    a = 0; b = 0; c.sample();
    a = 1; c.sample();
    $display("cov %0.2f", c.get_coverage(covd, tot));
    $display("covered %0d of %0d", covd, tot);
    void'(c.cp.get_coverage(covd, tot));
    $display("cp: %0d of %0d", covd, tot);
    void'(c.x.get_inst_coverage(covd, tot));
    $display("x: %0d of %0d", covd, tot);
    $display("coverage_get %0d max %0d stmt %0d", $coverage_get(0, 0, "top"), $coverage_get_max(0, 0, "top"), $coverage_get(22, 0, "top"));
    r = $coverage_save(0, "talos_cov_db.db");
    $display("save %0d", r);
    void'($coverage_control(2, 0, 0, "top"));
    $display("after reset %0.2f", c.get_coverage());
    r = $coverage_merge(0, "talos_cov_db.db");
    $display("merge %0d: %0.2f", r, c.get_coverage());
    r = $coverage_merge(0, "talos_cov_db.db");
    $display("merge %0d: %0.2f", r, c.get_coverage());
    r = $coverage_merge(0, "talos_no_such_file.db");
    $display("missing %0d", r);
    $coverage_save(0, "talos_cov_db.db");
    fd = $fopen("talos_cov_db.db", "r");
    while ($fgets(line, fd)) $write("%s", line);
    $fclose(fd);
  end
endmodule
