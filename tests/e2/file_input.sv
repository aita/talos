module tb;
  integer fd, r, a, b, c;
  reg [63:0] s;
  reg [8*40-1:0] line;
  real f;
  reg [7:0] mem [0:3];
  reg [15:0] w;
  initial begin
    fd = $fopen("tests/e2/file_input.dat", "w");
    $fwrite(fd, "12 ff 101 hello 3.5\n");
    $fwrite(fd, "line two\n");
    $fwrite(fd, "-7,8:9\n");
    $fwrite(fd, "ABCDEF");
    $fclose(fd);
    fd = $fopen("tests/e2/file_input.dat", "r");
    r = $fscanf(fd, "%d %h %b %s %f", a, b, c, s, f);
    $display("r=%0d a=%0d b=%0d c=%0d s=%0s f=%f", r, a, b, c, s, f);
    r = $fgets(line, fd);  // rest of line 1
    $display("r=%0d pos=%0d", r, $ftell(fd));
    r = $fgets(line, fd);
    $display("r=%0d line=%0s", r, line);
    r = $fscanf(fd, "%d,%d:%d", a, b, c);
    $display("r=%0d %0d %0d %0d", r, a, b, c);
    r = $fgetc(fd);
    r = $fread(w, fd);
    $display("fread r=%0d w=%h", r, w);
    r = $fread(mem, fd);
    $display("fread r=%0d %h %h %h %h", r, mem[0], mem[1], mem[2], mem[3]);
    r = $fscanf(fd, "%d", a);
    $display("eof r=%0d feof=%0d", r, $feof(fd));
    r = $rewind(fd);
    r = $fscanf(fd, "%d", a);
    $display("rewind r=%0d a=%0d", r, a);
    r = $fseek(fd, 3, 0);
    r = $fscanf(fd, "%s", s);
    $display("seek s=%0s", s);
    $fclose(fd);
    r = $sscanf("x 0x1f 2.5e1 zz", "x %h %f %b", a, f, c);
    $display("sscanf r=%0d a=%0d f=%f", r, a, f);
    r = $sscanf("42 abc", "%*d %s", s);
    $display("r=%0d s=%0s", r, s);
  end
endmodule
