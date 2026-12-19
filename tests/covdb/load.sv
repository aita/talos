// coverage database flow (tests/run_cov_db.sh): loads the merged database
module top;
  bit [1:0] a;
  covergroup cg; cp: coverpoint a; endgroup
  cg c;
  initial begin
    $load_coverage_db("m.db");
    c = new;
    $display("%0.2f", c.get_coverage());
  end
endmodule
