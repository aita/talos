// coverage database flow (tests/run_cov_db.sh): one run per +A value
module top;
  bit [1:0] a;
  covergroup cg; cp: coverpoint a; endgroup
  cg c = new;
  initial begin
    $set_coverage_db_name("set.db");
    a = $value$plusargs("A=%d", a) ? a : 0;
    c.sample();
    $display("%0.2f", c.get_coverage());
  end
endmodule
