// Design for the third C VPI test (misc_vpi.c): user data of system task
// calls, systf and callback info, removing callbacks, multi-dimensional
// array indexing, comparing handles, vpi_chk_error, vpi_get64, files on
// multichannel descriptors (vpi_mcd_*), shared with $fopen.
module top;
  reg [7:0] mem2 [0:2][0:3];
  reg [3:0] sig = 0;
  reg [8*40:1] line;
  integer i, j, fd, c;
  initial begin
    for (i = 0; i < 3; i = i + 1)
      for (j = 0; j < 4; j = j + 1)
        mem2[i][j] = i * 16 + j;
    for (i = 0; i < 3; i = i + 1) $vpi_misc(i);
    #1 sig = 1;
    #1 $vpi_unwatch;
    #1 sig = 2;
    #1 $vpi_files;
    // a channel opened by the module, written by $fdisplay as well
    fd = $fopen("tests/vpi/misc_vpi.dat", "r");
    while (!$feof(fd)) begin
      c = $fgets(line, fd);
      if (c > 0) $write("file: %0s", line);
    end
    $fclose(fd);
  end
endmodule
