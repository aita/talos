// $fmonitor (several active at once, cancelled by $fclose), $fstrobe,
// $ftell/$fseek on an output file, $ungetc before the first read,
// $readmempath
module tb;
  integer fd1, fd2, fd3, a, b, r;
  reg [8*40-1:0] line;
  reg [7:0] mem [0:1];
  initial begin
    a = 0; b = 0;
    fd1 = $fopen("tests/sv/file_monitor1.dat", "w");
    fd2 = $fopen("tests/sv/file_monitor2.dat", "w");
    $fmonitor(fd1, "@%0t a=%0d", $time, a);
    $fmonitorh(fd2, "@%0t b=", $time, b);
    $fstrobe(fd2, "strobe a=%0d", a);
    a = 1;
    repeat (3) begin
      #1 a = a + 1;
      b = b + 2;
    end
    $fclose(fd1);
    #1 a = a + 1;
    b = b + 1;
    #1 $fclose(fd2);
    fd1 = $fopen("tests/sv/file_monitor1.dat", "r");
    while ($fgets(line, fd1)) $write("1: %0s", line);
    $fclose(fd1);
    fd2 = $fopen("tests/sv/file_monitor2.dat", "r");
    while ($fgets(line, fd2)) $write("2: %0s", line);
    $fclose(fd2);
    fd3 = $fopen("tests/sv/file_monitor3.dat", "w");
    $display("tell %0d", $ftell(fd3));
    $fwrite(fd3, "0123456789");
    $display("tell %0d", $ftell(fd3));
    r = $fseek(fd3, 2, 0);
    $display("seek %0d tell %0d", r, $ftell(fd3));
    $fwrite(fd3, "ab\n00\n01\n");
    $fclose(fd3);
    fd3 = $fopen("tests/sv/file_monitor3.dat", "r");
    r = $ungetc("#", fd3);
    $display("ungetc %0d %c", r, $fgetc(fd3));
    r = $fgets(line, fd3);
    $display("%0s", line);
    $display("ferror %0d [%0s]", $ferror(fd3, line), line);
    $fclose(fd3);
    $readmempath("tests/sv");
    $readmemh("file_monitor3.dat", mem, 0, 1);
    $display("%h %h", mem[0], mem[1]);
  end
endmodule
