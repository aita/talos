// Sub-arrays and slices passed by ref (see ref_subarray_alias.sv) to tasks
// running in parallel: each write is seen by the other processes at once.
module t;
  int a[4][3];
  int b[8];
  int c[2][3][4];
  task automatic wr(ref int f[3], input int v);
    f[1] = v;
    #1;
    f[2] = v + 1;
  endtask
  task automatic wr4(ref int f[4]);
    f[0] = 100;
    #2;
    f[3] = 103;
  endtask
  task automatic wr1(ref int f);
    f = 55;
    #1;
    f = 56;
  endtask
  initial begin
    fork
      wr(a[2], 7);
      wr(b[1:3], 9);
      wr4(b[4:7]);
      wr4(c[1][2]);
      wr1(a[1][1]);
      begin
        #0;
        $display("t0: %p | %p | %p | %0d", a[2], b, c[1][2], a[1][1]);
        #1;
        $display("t1: %p | %p | %p", a[2], b, c[1][2]);
      end
    join
    $display("end: %p | %p | %p", a[2], b, c[1][2]);
  end
endmodule

