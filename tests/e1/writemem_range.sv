// $writememh / $writememb (whole memory, start address, start and end in
// both directions) and $readmemh / $readmemb with @addresses, comments,
// x / z digits, underscores and start / end addresses
module top;
  reg [7:0] m [0:5];
  reg [7:0] r [0:7];
  reg [3:0] q [1:4];
  integer fd, i, c;
  reg [8*40:1] line;

  task show(input [8*40:1] name);
    begin
      fd = $fopen(name, "r");
      while (!$feof(fd)) begin
        c = $fgets(line, fd);
        // Icarus writes a "// 0x..." address comment first
        if (c > 0 && line[c*8 -: 16] != "//") $write("%0s: %0s", name, line);
      end
      $fclose(fd);
    end
  endtask

  initial begin
    for (i = 0; i < 6; i = i + 1) m[i] = i * 37;
    m[2] = 8'bx01z_1010;
    m[4] = 8'hzz;
    $writememh("tests/e1/writemem_range_h.dat", m);
    show("tests/e1/writemem_range_h.dat");
    $writememb("tests/e1/writemem_range_b.dat", m);
    show("tests/e1/writemem_range_b.dat");
    $writememh("tests/e1/writemem_range_s.dat", m, 3);
    show("tests/e1/writemem_range_s.dat");
    $writememh("tests/e1/writemem_range_se.dat", m, 1, 2);
    show("tests/e1/writemem_range_se.dat");
    $writememb("tests/e1/writemem_range_down.dat", m, 4, 1);
    show("tests/e1/writemem_range_down.dat");

    fd = $fopen("tests/e1/writemem_range_rm.dat", "w");
    $fwrite(fd, "// comment\n11 22 /* block\n comment */ 33\n@5 aa\nx5 z_4\n");
    $fclose(fd);
    for (i = 0; i < 8; i = i + 1) r[i] = 8'h0f;
    $readmemh("tests/e1/writemem_range_rm.dat", r);
    for (i = 0; i < 8; i = i + 1) $display("r[%0d]=%b", i, r[i]);

    fd = $fopen("tests/e1/writemem_range_rb.dat", "w");
    $fwrite(fd, "0001 0010\n");
    $fclose(fd);
    for (i = 1; i < 5; i = i + 1) q[i] = 0;
    $readmemb("tests/e1/writemem_range_rb.dat", q, 2, 3);
    for (i = 1; i < 5; i = i + 1) $display("q[%0d]=%b", i, q[i]);
    fd = $fopen("tests/e1/writemem_range_rb4.dat", "w");
    $fwrite(fd, "0001 0010\n0011 01x1\n");
    $fclose(fd);
    $readmemb("tests/e1/writemem_range_rb4.dat", q, 4, 1);
    for (i = 1; i < 5; i = i + 1) $display("q[%0d]=%b", i, q[i]);
  end
endmodule
