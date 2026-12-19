// multichannel descriptors ($fopen without a mode, several channels or'ed
// with the stdout channel 1), $fseek from the current position and from
// the end, $ftell, $ungetc, $fgetc, $fflush, append mode
module top;
  integer m1, m2, fd, r, c, i;
  reg [8*20:1] s;
  initial begin
    m1 = $fopen("tests/e1/file_mcd_seek_1.dat");
    m2 = $fopen("tests/e1/file_mcd_seek_2.dat");
    $display("mcd bits: %0d %0d distinct=%0d", m1[31], m2[31], m1 != m2);
    $fdisplay(m1 | m2 | 1, "to all three");
    $fwrite(m1, "only one ");
    $fdisplay(m1, "%0d", 42);
    $fflush(m1);
    $fflush;
    $fclose(m1);
    $fclose(m2);
    fd = $fopen("tests/e1/file_mcd_seek_1.dat", "r");
    while ($fgets(s, fd)) $write("file1: %0s", s);
    $fclose(fd);
    fd = $fopen("tests/e1/file_mcd_seek_2.dat", "a");
    $fwrite(fd, "appended\n");
    $fclose(fd);
    fd = $fopen("tests/e1/file_mcd_seek_2.dat", "r");
    while ($fgets(s, fd)) $write("file2: %0s", s);
    // seek relative to the end and to the current position
    r = $fseek(fd, -9, 2);
    $display("seek end r=%0d tell=%0d", r, $ftell(fd));
    c = $fgetc(fd);
    $display("c=%s tell=%0d", c[7:0], $ftell(fd));
    r = $fseek(fd, 2, 1);
    c = $fgetc(fd);
    $display("cur+2: c=%s tell=%0d", c[7:0], $ftell(fd));
    r = $ungetc(8'h51, fd);
    $display("ungetc r=%0d tell=%0d", r, $ftell(fd));
    c = $fgetc(fd);
    $display("after ungetc c=%s", c[7:0]);
    r = $fseek(fd, 0, 0);
    for (i = 0; i < 3; i = i + 1) begin
      c = $fgetc(fd);
      $write("%s", c[7:0]);
    end
    $display("");
    r = $fseek(fd, 0, 2);
    c = $fgetc(fd);
    $display("at end: c=%0d feof=%0d", c, $feof(fd) != 0);
    $fclose(fd);
  end
endmodule
