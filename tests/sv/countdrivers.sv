// $countdrivers (IEEE 1364-2005 17.11.1, IEEE 1800-2017 D.2): drivers of a
// net bit driving 0, 1 or x (z is not counted), with resolved nets,
// strengths, gates, switches and forces; $fputc writes a character
module test;
  wire [3:0] plain, multi, sw, other;
  wire g;
  reg a = 1, b = 0;
  integer r, f, t, n0, n1, nx, fd;
  assign plain = 4'b10xz;
  assign multi = 4'b10xz;
  assign (weak0, weak1) multi = 4'bz1x0;
  assign (pull0, pull1) other = 4'b0x1z;
  tran tr[3:0] (sw, other);
  and (g, a, b);
  buf (g, a);
  task show(input integer r);
    $display("%0d %0d %0d %0d %0d %0d", r, f, t, n0, n1, nx);
  endtask
  initial begin
    #1;
    for (integer i = 0; i < 4; i++) begin
      r = $countdrivers(plain[i], f, t, n0, n1, nx); show(r);
      r = $countdrivers(multi[i], f, t, n0, n1, nx); show(r);
      r = $countdrivers(sw[i], f, t, n0, n1, nx); show(r);
    end
    r = $countdrivers(g, f, t, n0, n1, nx); show(r);
    force plain[1] = 1'b0;
    r = $countdrivers(plain[1], f, t, n0, n1, nx); show(r);
    release plain[1];
    r = $countdrivers(plain[1], f); $display("%0d %0d", r, f);
    fd = $fopen("talos_countdrivers.tmp", "wb");
    r = $fputc(8'h41, fd);
    $fclose(fd);
    fd = $fopen("talos_countdrivers.tmp", "rb");
    $display("%0d %0d %0d", r, $fgetc(fd), $fgetc(fd));
    $fclose(fd);
  end
endmodule
