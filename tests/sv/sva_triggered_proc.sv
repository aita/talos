// sequence .triggered in procedural code (IEEE 1800-2017 16.13.6, 9.4.4):
// the triggered status is set in the Observed region of the time step in
// which the sequence matches and stays set to the end of that time step.
// wait (s.triggered) resumes after the match; a process woken at the same
// clock edge in the Active region runs before the match is known and sees 0
// (the previous match was in an earlier time step).
module t;
  logic clk = 0, a = 0, b = 0, d = 0, e = 0;
  always #5 clk = ~clk;
  sequence abc; @(posedge clk) a ##1 b; endsequence
  sequence de; @(posedge clk) d ##1 e; endsequence
  sequence sp(x, y); @(posedge clk) x ##1 y; endsequence
  int n = 0, m = 0;
  always @(posedge clk) if (abc.triggered) $display("%0t active region sees abc.triggered", $time);
  always @(negedge clk) if (abc.triggered) $display("%0t next time step sees abc.triggered", $time);
  initial forever begin
    wait (abc.triggered || de.triggered);
    if (abc.triggered) $display("%0t abc succeeded", $time);
    if (de.triggered) $display("%0t de succeeded", $time);
    n++;
    @(negedge clk);
  end
  initial begin
    wait (sp(d, e).triggered);
    $display("%0t sp(d, e).triggered", $time);
  end
  initial forever begin
    @(abc);
    m++;
    $display("%0t @(abc) %0d, abc.triggered=%b de.triggered=%b", $time, m, abc.triggered, de.triggered);
  end
  initial begin
    @(negedge clk) a = 1;
    @(negedge clk) a = 0; b = 1;
    @(negedge clk) b = 0; d = 1;
    @(negedge clk) d = 0; e = 1;
    @(negedge clk) e = 0; a = 1; d = 1;
    @(negedge clk) a = 0; d = 0; b = 1; e = 1;
    @(negedge clk) b = 0; e = 0;
    repeat (2) @(negedge clk);
    $display("n=%0d m=%0d", n, m);
    $finish;
  end
endmodule
