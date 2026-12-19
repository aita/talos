// A sub-array or slice of a fixed-size unpacked array passed by ref is an
// alias of the actual's elements (13.5.2): writes through the formal are
// seen at once, also across delays inside the task, and by event
// controls; the indices are taken when the call starts; slices declared
// descending; a reference formal passed on by reference.
module t;
  int a[3:0][0:2];
  int d[7:0];
  int i;
  task automatic inner(ref int g[3]);
    g[0] = g[0] + 1;
    #1;
    g[2] = 50;
  endtask
  task automatic wr(ref int f[3]);
    f[0] = 11;
    i = 0;           // the index was taken at the call
    #1;
    f[1] = 12;
    inner(f);
  endtask
  task automatic wrd(ref int f[2:0]);
    f[2] = 21;  // the left element
    f[0] = 23;
    #3;
  endtask
  initial begin
    i = 2;
    fork
      wr(a[i]);
      begin
        #1 $display("t1 %p", a);
        #1 $display("t2 %p", a);
      end
    join
    $display("e1 %p", a);
    i = 5;
    fork
      wrd(d[i -: 3]);
      #1 $display("t3 %p", d);
    join
    fork
      wrd(d[2:0]);
      #1 $display("t4 %p", d);
    join
    i = 20;
    // out of range: nothing is written
    wrd(d[i -: 3]);
    $display("e2 %p", d);
  end
  always @(a[2][1]) $display("%0t change a[2][1] = %0d", $time, a[2][1]);
endmodule
