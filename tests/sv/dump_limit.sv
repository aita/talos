// $dumpvars with a list of variables (only those are dumped) and
// $dumplimit: dumping stops once the file reaches the size limit, with a
// comment saying so (IEEE 1800-2017 21.7.1.1, 21.7.1.5)
module top;
  reg [7:0] a = 0, b = 0, c = 0;
  integer fd, n, sz, times, limit_seen, after;
  string line;
  initial begin
    $dumpfile("talos_dump_limit.vcd");
    $dumpvars(0, top.a, b);
    $dumplimit(300);
    repeat (40) #1 begin a = a + 1; b = b + 2; c = c + 3; end
    $dumpflush;
    fd = $fopen("talos_dump_limit.vcd", "r");
    sz = 0; times = 0; limit_seen = 0; after = 0;
    while ($fgets(line, fd)) begin
      if (line.substr(0, 3) == "$var") $write("%s", line);
      if (line[0] == "#") times++;
      if (limit_seen) after++;
      if (line == "$comment Dump limit reached $end\n") limit_seen = 1;
      else sz += line.len();
    end
    $fclose(fd);
    $display("limit comment %0d, nothing after it %0d", limit_seen, after == 0);
    // the dump stops once the size reaches the limit: one record may cross it
    $display("stopped early %0d, at the limit %0d", times > 1 && times < 40, sz >= 300 && sz < 340);
  end
endmodule
